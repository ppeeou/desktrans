//! 끊임없이 이어지는 소리를 "발화" 단위로 자른다.
//!
//! Whisper는 일정 길이의 소리를 통째로 받아야 하므로, 실시간 자막을 만들려면 소리를
//! 적당한 곳에서 잘라 넘겨야 한다. 문장 중간에서 자르면 인식이 나빠지므로 말이 잠깐
//! 멈춘 곳에서 자른다.
//!
//! 규칙:
//! - 말소리가 들리면 발화를 시작한다. 첫소리가 잘리지 않게 직전 0.2초도 함께 담는다.
//! - 말이 0.6초 멈추면 발화를 끝낸다.
//! - 쉬지 않고 말해도 12초가 되면 강제로 끊는다(자막이 너무 늦어지지 않게).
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
const SILENCE_FRAMES_TO_END: usize = FRAMES_PER_SECOND * 6 / 10; // 0.6초
const MIN_SPEECH_FRAMES: usize = FRAMES_PER_SECOND / 5; // 0.2초
const MAX_SEGMENT_FRAMES: usize = FRAMES_PER_SECOND * 12; // 12초

/// 잘라낸 발화 하나.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechSegment {
    /// 16kHz 모노 샘플.
    pub samples: Vec<f32>,
    /// 스트림 시작부터 센, 이 발화의 첫 샘플 위치. 발화가 언제 시작됐는지 알려준다.
    pub start_sample: u64,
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
    speech_frames: usize,
    /// 가장 최근 말소리 이후로 이어진 조용한 프레임 수.
    trailing_silence_frames: usize,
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

    /// 지금 담고 있는 발화가 시작된 위치. 말하는 중이 아니면 없다.
    pub fn speech_in_progress_since(&self) -> Option<u64> {
        match &self.state {
            State::InSpeech(open) => Some(open.start_sample),
            State::Waiting { .. } => None,
        }
    }

    /// 소리가 끝났을 때 부른다. 담고 있던 발화가 있으면 마무리해 돌려준다.
    pub fn finish(&mut self) -> Option<SpeechSegment> {
        match std::mem::replace(&mut self.state, State::waiting()) {
            State::InSpeech(open) => open.into_segment_if_long_enough(),
            State::Waiting { .. } => None,
        }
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
                if !open.should_end() {
                    return None;
                }
                match std::mem::replace(&mut self.state, State::waiting()) {
                    State::InSpeech(finished) => finished.into_segment_if_long_enough(),
                    State::Waiting { .. } => None,
                }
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
        Self {
            samples,
            start_sample,
            speech_frames: 1,
            trailing_silence_frames: 0,
        }
    }

    fn add(&mut self, frame: &[f32], is_speech: bool) {
        self.samples.extend_from_slice(frame);
        if is_speech {
            self.speech_frames += 1;
            self.trailing_silence_frames = 0;
        } else {
            self.trailing_silence_frames += 1;
        }
    }

    fn should_end(&self) -> bool {
        self.trailing_silence_frames >= SILENCE_FRAMES_TO_END
            || self.samples.len() >= MAX_SEGMENT_FRAMES * FRAME_SAMPLES
    }

    fn into_segment_if_long_enough(self) -> Option<SpeechSegment> {
        (self.speech_frames >= MIN_SPEECH_FRAMES).then_some(SpeechSegment {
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
        let audio = [silence(1.0), speech(2.0), silence(1.0)].concat();

        let segments = segmenter.push(&audio);

        assert_eq!(segments.len(), 1);
        // 직전 0.2초 + 말 2초 + 끝을 확인하는 데 걸린 0.6초.
        assert!((seconds(&segments[0]) - 2.8).abs() < 0.01);
        // 말은 1초에 시작했고, 그보다 0.2초 앞에서부터 담았다.
        assert_eq!(segments[0].start_sample, (0.8 * SECOND as f32) as u64);
    }

    #[test]
    fn a_short_pause_does_not_split_the_speech() {
        let mut segmenter = segmenter();
        let audio = [speech(1.0), silence(0.3), speech(1.0), silence(1.0)].concat();

        let segments = segmenter.push(&audio);

        assert_eq!(segments.len(), 1);
    }

    #[test]
    fn a_long_pause_splits_the_speech_in_two() {
        let mut segmenter = segmenter();
        let audio = [speech(1.0), silence(1.0), speech(1.0), silence(1.0)].concat();

        let segments = segmenter.push(&audio);

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].start_sample, 0);
        // 두 번째 말은 2초에 시작했고, 0.2초 앞에서부터 담았다.
        assert_eq!(segments[1].start_sample, (1.8 * SECOND as f32) as u64);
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
    fn a_click_too_short_to_be_speech_is_dropped() {
        let mut segmenter = segmenter();
        let audio = [silence(1.0), speech(0.1), silence(1.0)].concat();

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
    fn reports_where_the_speech_in_progress_started() {
        let mut segmenter = segmenter();
        assert_eq!(segmenter.speech_in_progress_since(), None);

        segmenter.push(&[silence(1.0), speech(0.5)].concat());
        assert_eq!(
            segmenter.speech_in_progress_since(),
            Some((0.8 * SECOND as f32) as u64)
        );

        segmenter.push(&silence(1.0));
        assert_eq!(segmenter.speech_in_progress_since(), None);
    }

    #[test]
    fn the_result_does_not_depend_on_how_the_audio_is_chunked() {
        let audio = [silence(1.0), speech(2.0), silence(1.0), speech(1.5)].concat();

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
