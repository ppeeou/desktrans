//! 소리가 얼마나 큰지를 0~1 사이 숫자로 나타낸다. 설정 창의 입력 레벨 표시에 쓴다.
//!
//! 사람 귀는 소리 크기를 비율(데시벨)로 느끼므로, 화면 눈금도 데시벨 기준으로 만든다.
//! 그래야 작은 말소리도 눈금이 눈에 띄게 움직인다.

/// 이보다 작은 소리는 눈금 0으로 본다. 0dB가 낼 수 있는 가장 큰 소리다.
const SILENCE_DB: f32 = -60.0;

/// 샘플들의 평균적인 크기를 0.0(무음) ~ 1.0(최대)로 돌려준다.
pub fn level_of(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mean_square =
        samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32;
    let rms = mean_square.sqrt();
    if rms <= 0.0 {
        return 0.0;
    }
    let decibels = 20.0 * rms.log10();
    ((decibels - SILENCE_DB) / -SILENCE_DB).clamp(0.0, 1.0)
}

/// 끊임없이 들어오는 샘플을 일정한 길이로 끊어, 구간마다 레벨을 하나씩 낸다.
///
/// 장치가 주는 조각의 길이는 제각각이라, 조각마다 레벨을 내면 화면 갱신 주기가 들쭉날쭉해진다.
pub struct LevelMeter {
    samples_per_reading: usize,
    collected: Vec<f32>,
}

impl LevelMeter {
    pub fn new(samples_per_reading: usize) -> Self {
        Self {
            samples_per_reading: samples_per_reading.max(1),
            collected: Vec::new(),
        }
    }

    /// 샘플을 넣고, 그 사이 완성된 구간들의 레벨을 순서대로 받는다. 없으면 빈 벡터.
    pub fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        self.collected.extend_from_slice(samples);
        let complete_len = self.collected.len() - self.collected.len() % self.samples_per_reading;
        let levels = self.collected[..complete_len]
            .chunks_exact(self.samples_per_reading)
            .map(level_of)
            .collect();
        self.collected.drain(..complete_len);
        levels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_zero() {
        assert_eq!(level_of(&[0.0; 100]), 0.0);
        assert_eq!(level_of(&[]), 0.0);
    }

    #[test]
    fn the_loudest_possible_signal_is_one() {
        assert_eq!(level_of(&[1.0, -1.0, 1.0, -1.0]), 1.0);
    }

    #[test]
    fn a_signal_ten_times_quieter_drops_by_a_third_of_the_scale() {
        // 10배 작으면 -20dB. 눈금 전체가 60dB이므로 1/3만큼 내려간다.
        let level = level_of(&[0.1, -0.1, 0.1, -0.1]);

        assert!((level - 2.0 / 3.0).abs() < 1e-4, "level = {level}");
    }

    #[test]
    fn sounds_below_the_floor_are_zero() {
        assert_eq!(level_of(&[0.0001; 10]), 0.0);
    }

    #[test]
    fn the_meter_reports_once_per_full_interval() {
        let mut meter = LevelMeter::new(4);

        assert_eq!(meter.push(&[1.0, 1.0, 1.0]), Vec::<f32>::new());
        assert_eq!(meter.push(&[1.0, 0.0]), [1.0]);
        // 앞에서 남은 1개 + 새로 7개 = 8개 → 구간 2개.
        assert_eq!(meter.push(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]), [0.0, 1.0]);
    }
}
