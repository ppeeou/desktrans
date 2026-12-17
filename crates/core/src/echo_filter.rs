//! 마이크가 스피커 소리를 다시 잡은 것(메아리)을 가려낸다.
//!
//! 시스템 오디오와 마이크를 함께 받아쓸 때 스피커로 소리를 틀면, 상대방의 말이 시스템
//! 오디오로 한 번, 마이크로 또 한 번 들어와 회의록에 두 번 적힌다.
//!
//! 가려내는 기준은 시간이다. 마이크 발화가 이어진 시간의 절반 이상 동안 시스템 오디오에서도
//! 말소리가 나고 있었다면 메아리로 본다. 상대방이 말하는 동안 내가 겹쳐 말한 것도 함께
//! 버려진다는 한계가 있어서, 설정에서 끌 수 있다.
//!
//! 위치는 모두 16kHz 샘플 단위이고, 두 소스의 캡처가 거의 동시에 시작된다고 가정한다.

use std::collections::VecDeque;
use std::ops::Range;

/// 기억해 둘 최근 시스템 발화 수. 마이크 발화는 늦어도 몇 초 안에 판정되므로 이 정도면 넉넉하다.
const REMEMBERED_SYSTEM_UTTERANCES: usize = 16;

#[derive(Default)]
pub struct EchoFilter {
    /// 최근에 끝난 시스템 오디오 발화들이 차지한 구간.
    system_speech: VecDeque<Range<u64>>,
}

impl EchoFilter {
    /// 시스템 오디오에서 발화 하나가 끝났음을 알린다.
    pub fn system_spoke(&mut self, range: Range<u64>) {
        self.system_speech.push_back(range);
        if self.system_speech.len() > REMEMBERED_SYSTEM_UTTERANCES {
            self.system_speech.pop_front();
        }
    }

    /// 마이크 발화가 메아리인지 판단한다.
    ///
    /// `system_speaking_since`는 시스템 오디오에서 아직 끝나지 않은 발화가 시작된 위치다
    /// (말하는 중이 아니면 `None`). 아직 끝나지 않았으므로 그 뒤로는 계속 말소리로 본다.
    pub fn is_echo(&self, microphone: &Range<u64>, system_speaking_since: Option<u64>) -> bool {
        let still_speaking = system_speaking_since.map(|start| start..u64::MAX);
        let overlapped: u64 = self
            .system_speech
            .iter()
            .chain(&still_speaking)
            .map(|system| overlap(microphone, system))
            .sum();
        let length = microphone.end.saturating_sub(microphone.start);
        length > 0 && overlapped * 2 >= length
    }
}

/// 두 구간이 겹치는 길이.
fn overlap(a: &Range<u64>, b: &Range<u64>) -> u64 {
    a.end.min(b.end).saturating_sub(a.start.max(b.start))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 16_000;

    /// `from`초부터 `to`초까지의 구간.
    fn seconds(from: u64, to: u64) -> Range<u64> {
        from * SECOND..to * SECOND
    }

    #[test]
    fn speech_while_the_system_is_silent_is_not_an_echo() {
        let filter = EchoFilter::default();

        assert!(!filter.is_echo(&seconds(0, 2), None));
    }

    #[test]
    fn speech_at_the_same_time_as_system_speech_is_an_echo() {
        let mut filter = EchoFilter::default();
        filter.system_spoke(seconds(10, 14));

        assert!(filter.is_echo(&seconds(10, 14), None));
    }

    #[test]
    fn speech_after_the_system_finished_is_not_an_echo() {
        let mut filter = EchoFilter::default();
        filter.system_spoke(seconds(10, 14));

        // 상대방 말이 끝난 뒤의 내 대답.
        assert!(!filter.is_echo(&seconds(15, 18), None));
    }

    #[test]
    fn it_takes_at_least_half_the_utterance_overlapping_to_be_an_echo() {
        let mut filter = EchoFilter::default();
        filter.system_spoke(seconds(10, 14));

        // 4초 중 2초가 겹친다: 메아리.
        assert!(filter.is_echo(&seconds(12, 16), None));
        // 4초 중 1초만 겹친다: 상대방 말이 끝날 즈음 시작한 내 말.
        assert!(!filter.is_echo(&seconds(13, 17), None));
    }

    #[test]
    fn system_speech_that_has_not_finished_yet_counts_too() {
        let filter = EchoFilter::default();

        // 시스템 오디오는 10초부터 계속 말하는 중이다.
        assert!(filter.is_echo(&seconds(11, 13), Some(10 * SECOND)));
        assert!(!filter.is_echo(&seconds(5, 8), Some(10 * SECOND)));
    }

    #[test]
    fn overlap_with_several_system_utterances_adds_up() {
        let mut filter = EchoFilter::default();
        filter.system_spoke(seconds(10, 11));
        filter.system_spoke(seconds(12, 13));

        // 4초 중 1초 + 1초가 겹친다.
        assert!(filter.is_echo(&seconds(10, 14), None));
    }

    #[test]
    fn only_recent_system_speech_is_remembered() {
        let mut filter = EchoFilter::default();
        filter.system_spoke(seconds(0, 4));
        for index in 0..REMEMBERED_SYSTEM_UTTERANCES as u64 {
            filter.system_spoke(seconds(100 + index * 10, 104 + index * 10));
        }

        assert!(!filter.is_echo(&seconds(0, 4), None));
    }
}
