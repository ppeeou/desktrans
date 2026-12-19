//! 받아쓰기가 소리를 따라가고 있는지 지켜본다.
//!
//! 음성 인식 모델이 PC에 비해 무거우면 받아쓰기 한 번이 오래 걸리고, 그동안 들어온 소리는
//! 처리되지 못한 채 기다린다. 그러면 자막이 말보다 몇 초씩 늦는다. 사용자는 이유를 알 수
//! 없으므로, 그런 상태가 이어지면 알려서 더 가벼운 모델을 고르게 한다.
//!
//! 판단 기준은 "소리 조각이 도착해서 처리되기까지 기다린 시간"이다.
//! 한 번 늦었다고 바로 알리지는 않는다. 모델이 처음 돌 때는 원래 조금 느리다.

use std::time::Duration;

/// 소리 조각이 이보다 오래 기다렸으면 "늦게 처리했다"고 본다.
const LATE_AFTER: Duration = Duration::from_secs(3);

/// 늦게 처리한 소리가 이만큼 쌓이면 뒤처졌다고 알린다.
const BEHIND_AFTER_LATE_AUDIO: Duration = Duration::from_secs(5);

/// 제때 처리한 소리가 이만큼 이어지면 다시 따라잡았다고 본다.
const CAUGHT_UP_AFTER_ON_TIME_AUDIO: Duration = Duration::from_secs(30);

/// 받아쓰기의 속도가 달라진 순간.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaceChange {
    /// 소리를 따라가지 못하기 시작했다.
    FellBehind,
    /// 다시 소리를 따라가고 있다.
    CaughtUp,
}

#[derive(Debug, Default)]
pub struct LagMonitor {
    is_behind: bool,
    /// 늦게 처리한 소리의 길이. 한동안 제때 처리하면 0으로 돌아간다.
    late_audio: Duration,
    /// 마지막으로 늦은 뒤로, 제때 처리한 소리의 길이.
    on_time_audio: Duration,
}

impl LagMonitor {
    /// 길이가 `audio`인 소리 조각을, 도착하고 `waited`만큼 지나서 처리했음을 알린다.
    /// 이 조각으로 상태가 바뀌었으면 그 변화를 돌려준다.
    pub fn observe(&mut self, waited: Duration, audio: Duration) -> Option<PaceChange> {
        if waited >= LATE_AFTER {
            self.late_audio += audio;
            self.on_time_audio = Duration::ZERO;
            if !self.is_behind && self.late_audio >= BEHIND_AFTER_LATE_AUDIO {
                self.is_behind = true;
                return Some(PaceChange::FellBehind);
            }
            return None;
        }

        self.on_time_audio += audio;
        if self.on_time_audio < CAUGHT_UP_AFTER_ON_TIME_AUDIO {
            return None;
        }
        self.late_audio = Duration::ZERO;
        if self.is_behind {
            self.is_behind = false;
            return Some(PaceChange::CaughtUp);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON_TIME: Duration = Duration::from_millis(50);
    const LATE: Duration = Duration::from_secs(4);
    const ONE_SECOND: Duration = Duration::from_secs(1);

    /// 1초짜리 조각 `seconds`개를 같은 지연으로 처리했을 때 생긴 변화들.
    fn observe_seconds(
        monitor: &mut LagMonitor,
        waited: Duration,
        seconds: usize,
    ) -> Vec<PaceChange> {
        (0..seconds)
            .filter_map(|_| monitor.observe(waited, ONE_SECOND))
            .collect()
    }

    #[test]
    fn sound_handled_on_time_reports_nothing() {
        let mut monitor = LagMonitor::default();

        assert_eq!(observe_seconds(&mut monitor, ON_TIME, 120), []);
    }

    #[test]
    fn one_slow_moment_is_not_reported() {
        let mut monitor = LagMonitor::default();

        assert_eq!(observe_seconds(&mut monitor, LATE, 4), []);
        assert_eq!(observe_seconds(&mut monitor, ON_TIME, 120), []);
    }

    #[test]
    fn enough_late_sound_is_reported_once() {
        let mut monitor = LagMonitor::default();

        assert_eq!(
            observe_seconds(&mut monitor, LATE, 20),
            [PaceChange::FellBehind]
        );
    }

    #[test]
    fn slow_moments_that_keep_coming_back_add_up() {
        let mut monitor = LagMonitor::default();
        let mut changes = Vec::new();

        // 2초 늦고 10초 제때 처리하기를 되풀이한다. 따라잡을 틈(30초)이 없다.
        for _ in 0..3 {
            changes.extend(observe_seconds(&mut monitor, LATE, 2));
            changes.extend(observe_seconds(&mut monitor, ON_TIME, 10));
        }

        assert_eq!(changes, [PaceChange::FellBehind]);
    }

    #[test]
    fn slow_moments_far_apart_do_not_add_up() {
        let mut monitor = LagMonitor::default();
        let mut changes = Vec::new();

        for _ in 0..5 {
            changes.extend(observe_seconds(&mut monitor, LATE, 2));
            changes.extend(observe_seconds(&mut monitor, ON_TIME, 30));
        }

        assert_eq!(changes, []);
    }

    #[test]
    fn catching_up_is_reported_after_a_stretch_of_sound_handled_on_time() {
        let mut monitor = LagMonitor::default();
        observe_seconds(&mut monitor, LATE, 10);

        assert_eq!(observe_seconds(&mut monitor, ON_TIME, 29), []);
        assert_eq!(
            observe_seconds(&mut monitor, ON_TIME, 1),
            [PaceChange::CaughtUp]
        );
    }

    #[test]
    fn falling_behind_again_after_catching_up_is_reported_again() {
        let mut monitor = LagMonitor::default();
        observe_seconds(&mut monitor, LATE, 10);
        observe_seconds(&mut monitor, ON_TIME, 30);

        assert_eq!(
            observe_seconds(&mut monitor, LATE, 10),
            [PaceChange::FellBehind]
        );
    }
}
