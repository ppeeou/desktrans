//! 소리 크기로 말소리를 가려내는 감지기.
//!
//! 원리는 단순하다. "배경 소음보다 충분히 큰 소리는 말소리"로 본다.
//! 배경 소음의 크기는 환경마다 다르므로(조용한 방, 에어컨, 디지털 무음) 고정값을 쓰지 않고
//! 들으면서 계속 추정한다.
//!
//! - 지금 소리가 추정치보다 작으면, 그게 새 배경 소음이다(즉시 내린다).
//! - 그렇지 않으면 추정치를 아주 천천히 올린다. 소음이 커진 환경에 적응하기 위해서다.
//!   말하는 동안에도 조금씩 오르지만, 말 사이의 짧은 틈마다 다시 내려가므로 문제없다.
//!
//! 신경망 기반 감지기보다 덜 정확하지만 모델 파일이 필요 없고 매우 가볍다.
//! 말소리가 아닌 큰 소리(박수, 음악)가 섞여 들어가면 Whisper 쪽에서 걸러진다.

use crate::audio::mono16k::TARGET_SAMPLE_RATE;
use crate::ports::SpeechDetector;
use crate::segmenter::FRAME_SAMPLES;

/// 배경 소음보다 이만큼 커야 말소리로 본다.
const MARGIN_ABOVE_NOISE_DB: f32 = 10.0;

/// 배경 소음이 아무리 작아도, 이보다 작은 소리는 말소리로 보지 않는다.
const QUIETEST_SPEECH_DB: f32 = -50.0;

/// 배경 소음 추정치가 1초에 오르는 양.
const NOISE_RISE_DB_PER_SECOND: f32 = 1.0;

/// 완전한 디지털 무음(-무한대 dB)을 다루기 위한 하한.
const DIGITAL_SILENCE_DB: f32 = -100.0;

#[derive(Default)]
pub struct EnergySpeechDetector {
    /// 배경 소음 크기의 추정치. 첫 프레임을 듣기 전에는 없다.
    noise_floor_db: Option<f32>,
}

impl SpeechDetector for EnergySpeechDetector {
    fn is_speech(&mut self, frame: &[f32]) -> bool {
        let loudness_db = loudness_in_db(frame);
        let noise_floor_db = self.updated_noise_floor(loudness_db);
        loudness_db > (noise_floor_db + MARGIN_ABOVE_NOISE_DB).max(QUIETEST_SPEECH_DB)
    }
}

impl EnergySpeechDetector {
    fn updated_noise_floor(&mut self, loudness_db: f32) -> f32 {
        let rise_per_frame =
            NOISE_RISE_DB_PER_SECOND * FRAME_SAMPLES as f32 / TARGET_SAMPLE_RATE as f32;
        let updated = match self.noise_floor_db {
            // 처음 들리는 소리는 일단 배경 소음으로 가정한다. 말소리였다면 곧 내려간다.
            None => loudness_db,
            Some(current) => (current + rise_per_frame).min(loudness_db),
        };
        self.noise_floor_db = Some(updated);
        updated
    }
}

/// 프레임의 평균적인 크기를 데시벨로. 0dB가 낼 수 있는 가장 큰 소리다.
fn loudness_in_db(frame: &[f32]) -> f32 {
    if frame.is_empty() {
        return DIGITAL_SILENCE_DB;
    }
    let mean_square = frame.iter().map(|sample| sample * sample).sum::<f32>() / frame.len() as f32;
    (10.0 * mean_square.log10()).max(DIGITAL_SILENCE_DB)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAMES_PER_SECOND: usize = TARGET_SAMPLE_RATE as usize / FRAME_SAMPLES;

    /// 일정한 크기(진폭)의 소리 프레임.
    fn frame_at(amplitude: f32) -> Vec<f32> {
        vec![amplitude; FRAME_SAMPLES]
    }

    /// 같은 크기의 프레임을 여러 번 들려주고 판정들을 모은다.
    fn hear(detector: &mut EnergySpeechDetector, amplitude: f32, frames: usize) -> Vec<bool> {
        (0..frames)
            .map(|_| detector.is_speech(&frame_at(amplitude)))
            .collect()
    }

    const ROOM_NOISE: f32 = 0.01; // -40dB
    const VOICE: f32 = 0.2; // -14dB

    #[test]
    fn digital_silence_is_not_speech() {
        let mut detector = EnergySpeechDetector::default();

        assert!(hear(&mut detector, 0.0, 10).iter().all(|&speech| !speech));
    }

    #[test]
    fn a_voice_after_silence_is_speech() {
        let mut detector = EnergySpeechDetector::default();
        hear(&mut detector, 0.0, 10);

        assert!(hear(&mut detector, VOICE, 10).iter().all(|&speech| speech));
    }

    #[test]
    fn steady_room_noise_is_not_speech_but_a_voice_over_it_is() {
        let mut detector = EnergySpeechDetector::default();

        let noise = hear(&mut detector, ROOM_NOISE, 50);
        let voice = hear(&mut detector, VOICE, 10);
        let noise_again = hear(&mut detector, ROOM_NOISE, 10);

        assert!(noise.iter().all(|&speech| !speech));
        assert!(voice.iter().all(|&speech| speech));
        assert!(noise_again.iter().all(|&speech| !speech));
    }

    #[test]
    fn very_quiet_sounds_are_not_speech_even_over_digital_silence() {
        let mut detector = EnergySpeechDetector::default();
        hear(&mut detector, 0.0, 10);

        // -60dB. 무음보다는 훨씬 크지만 말소리라기엔 너무 작다.
        assert!(hear(&mut detector, 0.001, 10).iter().all(|&speech| !speech));
    }

    #[test]
    fn starting_in_the_middle_of_speech_recovers_at_the_first_pause() {
        let mut detector = EnergySpeechDetector::default();

        // 첫 소리를 배경 소음으로 가정하므로 처음에는 말소리로 보지 못한다.
        hear(&mut detector, VOICE, 5);
        // 말이 잠깐 끊기면 진짜 배경 소음을 알게 된다.
        hear(&mut detector, ROOM_NOISE, 5);

        assert!(hear(&mut detector, VOICE, 5).iter().all(|&speech| speech));
    }

    #[test]
    fn adapts_when_the_room_gets_noisier() {
        let mut detector = EnergySpeechDetector::default();
        hear(&mut detector, 0.001, 10); // 조용한 방(-60dB)

        // 에어컨이 켜져 소음이 -35dB로 커졌다. 처음에는 말소리로 착각한다.
        let louder_noise = 0.018;
        let at_first = hear(&mut detector, louder_noise, 5);
        // 추정치가 1초에 1dB씩 올라, 20초쯤 지나면 배경 소음으로 받아들인다.
        hear(&mut detector, louder_noise, 20 * FRAMES_PER_SECOND);
        let after_adapting = hear(&mut detector, louder_noise, 5);

        assert!(at_first.iter().all(|&speech| speech));
        assert!(after_adapting.iter().all(|&speech| !speech));
    }
}
