use crate::ports::SpeechDetector;

/// 큰 소리(진폭 0.5 초과)가 들어 있는 프레임을 말소리로 보는 가짜 감지기.
///
/// 테스트에서 `1.0`으로 채운 구간은 "말", `0.0`으로 채운 구간은 "침묵"이 된다.
pub struct LoudIsSpeech;

impl SpeechDetector for LoudIsSpeech {
    fn is_speech(&mut self, frame: &[f32]) -> bool {
        frame.iter().any(|sample| sample.abs() > 0.5)
    }
}
