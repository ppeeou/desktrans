//! 끊임없이 이어지는 소리를 "발화" 단위로 자른다.
//!
//! Whisper는 일정 길이의 소리를 통째로 받아야 하므로, 실시간 자막을 만들려면 소리를
//! 적당한 곳에서 잘라 넘겨야 한다. 문장 중간에서 자르면 인식이 나빠지므로 말이 잠깐
//! 멈춘 곳에서 자른다.
//!
//! 규칙:
//! - 말소리가 들리면 발화를 시작한다. 첫소리가 잘리지 않게 직전 0.2초도 함께 담는다.
//! - 말이 1초 멈추면 발화를 끝낸다.
//! - 쉬지 않고 말해도 12초가 되면 강제로 끊는다(한 번에 받아쓸 소리가 너무 길어지지 않게).
//!   이때 딱 12초 지점이 아니라 최근 2초 가운데 가장 조용한 순간에서 끊는다. 아무 데서나
//!   끊으면 낱말 한가운데가 잘려 앞뒤 발화 모두에서 그 낱말이 사라진다.
//! - 말소리가 0.2초도 안 되는 발화는 버린다(딸깍 소리, 기침 등).
//!
//! 말소리인지는 `SpeechDetector`가 20ms 프레임 단위로 판단한다.

use std::collections::VecDeque;
use std::ops::Range;

use crate::ports::SpeechDetector;

/// 말소리 판단의 단위. 16kHz에서 320샘플 = 20ms.
pub const FRAME_SAMPLES: usize = 320;

const FRAMES_PER_SECOND: usize = 50;
const PRE_ROLL_FRAMES: usize = FRAMES_PER_SECOND / 5; // 0.2초
/// 말이 이만큼 멈추면 발화가 끝난 것으로 본다(1초).
///
/// 말 속의 쉼은 대개 0.2~1초다. 낱말을 고르거나 숨을 쉬는 쉼이 여기에 든다. 1초를 넘는 쉼은
/// 대개 말이 실제로 끝났거나 화제가 바뀌는 자리다. 이보다 짧게 잡으면 문장 한가운데의 쉼에서
/// 발화가 끝나 문장이 토막 난다. 길게 잡는 대가는 발화의 마지막 문장이 그만큼 늦게 확정되는
/// 것뿐이다. 말하는 도중의 절은 이 값과 상관없이 먼저 나간다(`clause_committer` 참고).
const SILENCE_FRAMES_TO_END: usize = FRAMES_PER_SECOND;
const MIN_SPEECH_FRAMES: usize = FRAMES_PER_SECOND / 5; // 0.2초
const MAX_SEGMENT_FRAMES: usize = FRAMES_PER_SECOND * 12; // 12초
/// 너무 긴 발화를 끊을 때, 끊을 자리를 찾아보는 범위(발화의 끝에서부터).
const SPLIT_SEARCH_FRAMES: usize = FRAMES_PER_SECOND * 2; // 2초

/// 잘라낸 발화 하나.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechSegment {
    /// 16kHz 모노 샘플.
    pub samples: Vec<f32>,
    /// 스트림 시작부터 센, 이 발화의 첫 샘플 위치. 발화가 언제 시작됐는지 알려준다.
    pub start_sample: u64,
}

/// 아직 끝나지 않은 발화의 지금까지 모습.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeechInProgress<'a> {
    /// 스트림 시작부터 센, 이 발화의 첫 샘플 위치.
    pub start_sample: u64,
    /// 지금까지 담긴 16kHz 모노 샘플.
    pub samples: &'a [f32],
}

impl SpeechInProgress<'_> {
    /// 이 발화가 지금까지 스트림에서 차지한 구간(샘플 위치).
    pub fn range(&self) -> Range<u64> {
        self.start_sample..self.start_sample + self.samples.len() as u64
    }
}

impl SpeechSegment {
    /// 이 발화가 스트림에서 차지한 구간(샘플 위치).
    pub fn range(&self) -> Range<u64> {
        self.start_sample..self.start_sample + self.samples.len() as u64
    }
}

pub struct Segmenter {
    detector: Box<dyn SpeechDetector>,
    /// 프레임 하나를 채우지 못하고 남은 샘플.
    leftover: Vec<f32>,
    /// 지금까지 처리한 프레임 수.
    frames_seen: u64,
    state: State,
}

enum State {
    /// 말소리를 기다리는 중. 발화가 시작되면 앞에 붙일 최근 프레임을 들고 있다.
    Waiting { recent_frames: VecDeque<Vec<f32>> },
    /// 발화를 담는 중.
    InSpeech(OpenSegment),
}

struct OpenSegment {
    samples: Vec<f32>,
    start_sample: u64,
    /// 담긴 프레임마다, 말소리로 판단됐는지. 직전 0.2초(시작 전의 조용한 프레임)도 포함한다.
    frame_is_speech: Vec<bool>,
}

impl Segmenter {
    pub fn new(detector: Box<dyn SpeechDetector>) -> Self {
        Self {
            detector,
            leftover: Vec::new(),
            frames_seen: 0,
            state: State::waiting(),
        }
    }

    /// 16kHz 모노 샘플을 넣고, 그 사이 끝난 발화들을 받는다.
    pub fn push(&mut self, samples: &[f32]) -> Vec<SpeechSegment> {
        self.leftover.extend_from_slice(samples);
        let complete_len = self.leftover.len() - self.leftover.len() % FRAME_SAMPLES;
        let frames: Vec<f32> = self.leftover.drain(..complete_len).collect();

        let (frames, _) = frames.as_chunks::<FRAME_SAMPLES>();
        frames
            .iter()
            .filter_map(|frame| self.push_frame(frame))
            .collect()
    }

    /// 지금 담고 있는, 아직 끝나지 않은 발화. 말하는 중이 아니면 없다.
    pub fn speech_in_progress(&self) -> Option<SpeechInProgress<'_>> {
        match &self.state {
            State::InSpeech(open) => Some(SpeechInProgress {
                start_sample: open.start_sample,
                samples: &open.samples,
            }),
            State::Waiting { .. } => None,
        }
    }

    /// 소리가 끝났을 때 부른다. 담고 있던 발화가 있으면 마무리해 돌려준다.
    pub fn finish(&mut self) -> Option<SpeechSegment> {
        std::mem::replace(&mut self.state, State::waiting()).into_segment_if_long_enough()
    }

    fn push_frame(&mut self, frame: &[f32]) -> Option<SpeechSegment> {
        let is_speech = self.detector.is_speech(frame);
        let frame_start_sample = self.frames_seen * FRAME_SAMPLES as u64;
        self.frames_seen += 1;

        match &mut self.state {
            State::Waiting { recent_frames } => {
                if is_speech {
                    let open = OpenSegment::starting_with(recent_frames, frame, frame_start_sample);
                    self.state = State::InSpeech(open);
                } else {
                    recent_frames.push_back(frame.to_vec());
                    if recent_frames.len() > PRE_ROLL_FRAMES {
                        recent_frames.pop_front();
                    }
                }
                None
            }
            State::InSpeech(open) => {
                open.add(frame, is_speech);
                if open.paused_long_enough() {
                    let finished = std::mem::replace(&mut self.state, State::waiting());
                    return finished.into_segment_if_long_enough();
                }
                if open.is_too_long() {
                    let (finished, rest) = open.split_at_quietest_recent_moment();
                    self.state = match rest {
                        Some(rest) => State::InSpeech(rest),
                        None => State::waiting(),
                    };
                    return finished.into_segment_if_long_enough();
                }
                None
            }
        }
    }
}

impl State {
    fn waiting() -> Self {
        Self::Waiting {
            recent_frames: VecDeque::new(),
        }
    }

    fn into_segment_if_long_enough(self) -> Option<SpeechSegment> {
        match self {
            Self::InSpeech(open) => open.into_segment_if_long_enough(),
            Self::Waiting { .. } => None,
        }
    }
}

impl OpenSegment {
    /// 말소리가 시작된 프레임과, 그 직전의 조용한 프레임들로 발화를 시작한다.
    fn starting_with(
        recent_frames: &VecDeque<Vec<f32>>,
        first_speech_frame: &[f32],
        first_speech_frame_start: u64,
    ) -> Self {
        let mut samples: Vec<f32> = recent_frames.iter().flatten().copied().collect();
        let start_sample = first_speech_frame_start - samples.len() as u64;
        samples.extend_from_slice(first_speech_frame);
        let mut frame_is_speech = vec![false; recent_frames.len()];
        frame_is_speech.push(true);
        Self {
            samples,
            start_sample,
            frame_is_speech,
        }
    }

    fn add(&mut self, frame: &[f32], is_speech: bool) {
        self.samples.extend_from_slice(frame);
        self.frame_is_speech.push(is_speech);
    }

    /// 가장 최근 말소리 이후로, 발화가 끝났다고 볼 만큼 조용했는지.
    fn paused_long_enough(&self) -> bool {
        let trailing_silence_frames = self
            .frame_is_speech
            .iter()
            .rev()
            .take_while(|is_speech| !**is_speech)
            .count();
        trailing_silence_frames >= SILENCE_FRAMES_TO_END
    }

    fn is_too_long(&self) -> bool {
        self.frame_is_speech.len() >= MAX_SEGMENT_FRAMES
    }

    /// 너무 길어진 발화를 둘로 나눈다. 최근 2초 가운데 가장 조용한 프레임의 바로 뒤에서 나눈다.
    /// 뒤쪽에 말소리가 남아 있으면 그것으로 다음 발화를 이어 간다.
    fn split_at_quietest_recent_moment(&mut self) -> (State, Option<OpenSegment>) {
        let frames = self.frame_is_speech.len();
        let search_from = frames.saturating_sub(SPLIT_SEARCH_FRAMES);
        let energy_of = |frame: usize| -> f32 {
            self.samples[frame * FRAME_SAMPLES..(frame + 1) * FRAME_SAMPLES]
                .iter()
                .map(|sample| sample * sample)
                .sum()
        };
        // 똑같이 조용한 프레임이 여럿이면 가장 뒤의 것을 고른다(발화를 덜 잘게 나눈다).
        let quietest = (search_from..frames)
            .rev()
            .min_by(|a, b| energy_of(*a).total_cmp(&energy_of(*b)))
            .unwrap_or(frames - 1);
        let split_frame = quietest + 1;

        let rest_samples = self.samples.split_off(split_frame * FRAME_SAMPLES);
        let rest_is_speech = self.frame_is_speech.split_off(split_frame);
        let rest = rest_is_speech.contains(&true).then(|| OpenSegment {
            start_sample: self.start_sample + self.samples.len() as u64,
            samples: rest_samples,
            frame_is_speech: rest_is_speech,
        });
        let finished = OpenSegment {
            samples: std::mem::take(&mut self.samples),
            start_sample: self.start_sample,
            frame_is_speech: std::mem::take(&mut self.frame_is_speech),
        };
        (State::InSpeech(finished), rest)
    }

    fn into_segment_if_long_enough(self) -> Option<SpeechSegment> {
        let speech_frames = self
            .frame_is_speech
            .iter()
            .filter(|is_speech| **is_speech)
            .count();
        (speech_frames >= MIN_SPEECH_FRAMES).then_some(SpeechSegment {
            samples: self.samples,
            start_sample: self.start_sample,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::LoudIsSpeech;

    const SECOND: usize = 16_000;

    fn segmenter() -> Segmenter {
        Segmenter::new(Box::new(LoudIsSpeech))
    }

    fn silence(seconds: f32) -> Vec<f32> {
        vec![0.0; (SECOND as f32 * seconds) as usize]
    }

    fn speech(seconds: f32) -> Vec<f32> {
        vec![1.0; (SECOND as f32 * seconds) as usize]
    }

    fn seconds(segment: &SpeechSegment) -> f32 {
        segment.samples.len() as f32 / SECOND as f32
    }

    #[test]
    fn silence_alone_produces_nothing() {
        let mut segmenter = segmenter();

        assert_eq!(segmenter.push(&silence(5.0)), []);
        assert_eq!(segmenter.finish(), None);
    }

    #[test]
    fn speech_ends_after_a_pause() {
        let mut segmenter = segmenter();
        let audio = [silence(1.0), speech(2.0), silence(1.5)].concat();

        let segments = segmenter.push(&audio);

        assert_eq!(segments.len(), 1);
        // 직전 0.2초 + 말 2초 + 끝을 확인하는 데 걸린 1초.
        assert!((seconds(&segments[0]) - 3.2).abs() < 0.01);
        // 말은 1초에 시작했고, 그보다 0.2초 앞에서부터 담았다.
        assert_eq!(segments[0].start_sample, (0.8 * SECOND as f32) as u64);
    }

    #[test]
    fn a_pause_for_thought_in_mid_sentence_does_not_split_the_speech() {
        let mut segmenter = segmenter();
        // 낱말을 고르느라 0.8초 멈췄다가 말을 잇는다.
        let audio = [speech(1.0), silence(0.8), speech(1.0), silence(1.5)].concat();

        let segments = segmenter.push(&audio);

        assert_eq!(segments.len(), 1);
    }

    #[test]
    fn a_pause_of_a_second_or_more_splits_the_speech_in_two() {
        let mut segmenter = segmenter();
        let audio = [speech(1.0), silence(1.5), speech(1.0), silence(1.5)].concat();

        let segments = segmenter.push(&audio);

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].start_sample, 0);
        // 두 번째 말은 2.5초에 시작했고, 0.2초 앞에서부터 담았다.
        assert_eq!(segments[1].start_sample, (2.3 * SECOND as f32) as u64);
    }

    #[test]
    fn nonstop_speech_is_cut_every_twelve_seconds() {
        let mut segmenter = segmenter();

        let segments = segmenter.push(&speech(30.0));

        assert_eq!(segments.len(), 2);
        assert!((seconds(&segments[0]) - 12.0).abs() < 0.01);
        assert!((seconds(&segments[1]) - 12.0).abs() < 0.01);
        assert_eq!(segments[1].start_sample, 12 * SECOND as u64);
    }

    #[test]
    fn long_speech_is_cut_at_its_quietest_recent_moment_not_mid_word() {
        let mut segmenter = segmenter();
        // 11초 동안 말하다가 0.1초 동안 목소리가 잦아들고(낱말 사이), 다시 3초 동안 말한다.
        let softer_between_words = vec![0.6; SECOND / 10];
        let audio = [
            speech(11.0),
            softer_between_words,
            speech(3.0),
            silence(1.5),
        ]
        .concat();

        let segments = segmenter.push(&audio);

        assert_eq!(segments.len(), 2);
        // 12초 지점이 아니라, 잦아든 구간의 끝(11.1초)에서 나뉜다.
        assert!((seconds(&segments[0]) - 11.1).abs() < 0.01);
        assert_eq!(segments[1].start_sample, (11.1 * SECOND as f32) as u64);
        // 뒤쪽 발화는 이어지는 말 3초와, 끝을 확인하는 데 걸린 1초다.
        assert!((seconds(&segments[1]) - 4.0).abs() < 0.01);
    }

    #[test]
    fn a_click_too_short_to_be_speech_is_dropped() {
        let mut segmenter = segmenter();
        let audio = [silence(1.0), speech(0.1), silence(1.5)].concat();

        assert_eq!(segmenter.push(&audio), []);
    }

    #[test]
    fn finishing_returns_the_speech_still_in_progress() {
        let mut segmenter = segmenter();
        assert_eq!(segmenter.push(&speech(1.0)), []);

        let last = segmenter.finish().unwrap();

        assert!((seconds(&last) - 1.0).abs() < 0.01);
        assert_eq!(segmenter.finish(), None);
    }

    #[test]
    fn exposes_the_speech_in_progress_while_it_lasts() {
        let mut segmenter = segmenter();
        assert_eq!(segmenter.speech_in_progress(), None);

        segmenter.push(&[silence(1.0), speech(0.5)].concat());
        let in_progress = segmenter.speech_in_progress().unwrap();
        // 말은 1초에 시작했고, 직전 0.2초부터 담겼다.
        assert_eq!(in_progress.start_sample, (0.8 * SECOND as f32) as u64);
        assert_eq!(in_progress.samples.len(), (0.7 * SECOND as f32) as usize);
        assert_eq!(in_progress.range().end, (1.5 * SECOND as f32) as u64);

        segmenter.push(&silence(1.5));
        assert_eq!(segmenter.speech_in_progress(), None);
    }

    #[test]
    fn the_result_does_not_depend_on_how_the_audio_is_chunked() {
        let audio = [silence(1.0), speech(2.0), silence(1.5), speech(1.5)].concat();

        let mut whole = segmenter();
        let mut expected = whole.push(&audio);
        expected.extend(whole.finish());

        // 장치는 프레임 크기(320)와 무관한 길이로 조각을 준다.
        let mut pieces = segmenter();
        let mut actual: Vec<SpeechSegment> = audio
            .chunks(441)
            .flat_map(|piece| pieces.push(piece))
            .collect();
        actual.extend(pieces.finish());

        assert_eq!(actual, expected);
    }
}
