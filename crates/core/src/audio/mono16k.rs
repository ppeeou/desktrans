//! 장치마다 제각각인 오디오를 Whisper가 요구하는 형식(16kHz, 모노)으로 바꾼다.
//!
//! 두 가지 일을 한다.
//! 1. 채널 합치기: 프레임마다 모든 채널의 평균을 내 모노로 만든다.
//! 2. 샘플레이트 변환: 예를 들어 48kHz를 16kHz로 낮춘다.
//!
//! 샘플레이트를 낮출 때 3개 중 1개만 고르면, 새 샘플레이트가 담을 수 없는 높은 소리가
//! 엉뚱한 낮은 소리로 바뀌어 섞인다(에일리어싱). 그래서 출력 샘플 하나를 만들 때 주변 입력
//! 샘플 여러 개를 가중 평균해 높은 소리를 먼저 걸러낸다. 가중치는 표준적인
//! "창을 씌운 sinc 함수"를 쓴다.
//!
//! 소리는 조각조각 들어오므로 상태를 가진다. 어떻게 잘라서 넣든 결과는 같다.

use std::f64::consts::PI;

use super::{AudioChunk, AudioFormat};

/// Whisper가 요구하는 샘플레이트.
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// 출력 샘플 하나를 만들 때 좌우로 몇 "주기"만큼의 입력을 볼지. 클수록 정확하고 느리다.
/// 한 주기는 걸러낼 경계 주파수의 반 파장으로, 입력과 출력 중 느린 쪽의 샘플 간격과 같다.
const KERNEL_HALF_WIDTH_IN_CYCLES: u64 = 16;

/// 걸러낼 경계를 이론상 한계보다 조금 낮게 잡아, 경계 근처의 소리가 새지 않게 한다.
const CUTOFF_MARGIN: f64 = 0.95;

pub struct Mono16kConverter {
    format: AudioFormat,
    /// 아직 다 쓰지 않은 모노 입력.
    pending: Vec<f32>,
    /// 지금까지 `pending` 앞에서 버린 입력 샘플 수.
    inputs_forgotten: u64,
    /// 지금까지 만든 출력 샘플 수.
    outputs_produced: u64,
}

/// 입력 스트림 위의 한 지점. 스트림 시작이 0이다.
///
/// 위치를 소수로 누적해 더하면 오차가 쌓여, 입력을 어떻게 잘라 넣느냐에 따라 결과가
/// 달라진다. 그래서 `TARGET_SAMPLE_RATE`분의 1 입력 샘플을 단위로 하는 정수로 다룬다.
/// 이 단위에서는 출력 샘플 간격(입력 샘플레이트)과 필터 폭이 모두 정수다.
type InputPosition = u64;

const POSITION_UNITS_PER_INPUT_SAMPLE: u64 = TARGET_SAMPLE_RATE as u64;

impl Mono16kConverter {
    pub fn new(format: AudioFormat) -> Self {
        Self {
            format,
            pending: Vec::new(),
            inputs_forgotten: 0,
            outputs_produced: 0,
        }
    }

    /// 이 변환기가 받도록 만들어진 입력 형식.
    pub fn input_format(&self) -> AudioFormat {
        self.format
    }

    /// 입력 조각을 넣고, 지금까지 만들 수 있는 만큼의 16kHz 모노 샘플을 받는다.
    ///
    /// 출력 샘플을 만들려면 그 뒤쪽 입력도 조금 필요하므로, 입력의 끝부분은
    /// 다음 조각이 들어올 때까지 보류된다.
    pub fn push(&mut self, interleaved_samples: &[f32]) -> Vec<f32> {
        let mono = mix_down_to_mono(interleaved_samples, self.format.channels);
        if self.format.sample_rate == TARGET_SAMPLE_RATE {
            return mono;
        }
        self.pending.extend(mono);
        let output = self.resample_what_is_ready();
        self.forget_consumed_input();
        output
    }

    fn resample_what_is_ready(&mut self) -> Vec<f32> {
        let end_of_input =
            (self.inputs_forgotten + self.pending.len() as u64) * POSITION_UNITS_PER_INPUT_SAMPLE;
        let mut output = Vec::new();
        while self.next_output_position() + self.kernel_half_width() < end_of_input {
            output.push(self.filtered_sample_at(self.next_output_position()));
            self.outputs_produced += 1;
        }
        output
    }

    /// 다음 출력 샘플이 놓일 자리. 출력 샘플은 입력 샘플레이트만큼의 간격으로 놓인다.
    fn next_output_position(&self) -> InputPosition {
        self.outputs_produced * u64::from(self.format.sample_rate)
    }

    /// 출력 샘플 하나를 만들 때 좌우로 얼마나 멀리 있는 입력까지 볼지.
    fn kernel_half_width(&self) -> InputPosition {
        KERNEL_HALF_WIDTH_IN_CYCLES * u64::from(self.format.sample_rate.max(TARGET_SAMPLE_RATE))
    }

    /// `position` 주변의 입력 샘플을 가중 평균한다.
    fn filtered_sample_at(&self, position: InputPosition) -> f32 {
        let half_width = self.kernel_half_width();
        // 스트림이 시작되기 전은 무음으로 본다.
        let first_input = position
            .saturating_sub(half_width)
            .div_ceil(POSITION_UNITS_PER_INPUT_SAMPLE);
        let last_input = (position + half_width) / POSITION_UNITS_PER_INPUT_SAMPLE;

        let mut weighted_sum = 0.0;
        let mut weight_total = 0.0;
        for input in first_input..=last_input {
            let Some(&sample) = self.pending.get((input - self.inputs_forgotten) as usize) else {
                break;
            };
            let distance_in_units =
                (input * POSITION_UNITS_PER_INPUT_SAMPLE) as f64 - position as f64;
            let weight = self.kernel_weight(distance_in_units / half_width as f64);
            weighted_sum += weight * f64::from(sample);
            weight_total += weight;
        }
        // 가중치 합으로 나누어, 일정한 크기의 소리가 변환 후에도 같은 크기로 나오게 한다.
        (weighted_sum / weight_total) as f32
    }

    /// 출력 위치에서 떨어진 정도에 따른 입력 샘플의 가중치.
    /// `relative_distance`는 필터 폭에 대한 비율로, -1(왼쪽 끝) ~ 1(오른쪽 끝)이다.
    fn kernel_weight(&self, relative_distance: f64) -> f64 {
        let cycles = relative_distance * KERNEL_HALF_WIDTH_IN_CYCLES as f64;
        let window = 0.5 * (1.0 + (PI * relative_distance).cos());
        sinc(cycles * CUTOFF_MARGIN) * window
    }

    /// 다음 출력을 만드는 데 더는 필요 없는 앞쪽 입력을 버린다.
    fn forget_consumed_input(&mut self) {
        let first_still_needed = self
            .next_output_position()
            .saturating_sub(self.kernel_half_width())
            / POSITION_UNITS_PER_INPUT_SAMPLE;
        let droppable = first_still_needed.saturating_sub(self.inputs_forgotten);
        self.pending.drain(..droppable as usize);
        self.inputs_forgotten += droppable;
    }
}

/// 장치가 주는 조각을 그대로 받아 16kHz 모노로 바꾼다.
///
/// 형식은 첫 조각이 와야 알 수 있고, 사용자가 도중에 장치를 바꾸면 달라질 수도 있다.
/// 그때마다 `Mono16kConverter`를 새로 만들어 주는 얇은 포장이다.
#[derive(Default)]
pub struct ChunkConverter {
    current: Option<Mono16kConverter>,
}

impl ChunkConverter {
    pub fn push(&mut self, chunk: &AudioChunk) -> Vec<f32> {
        let converter = match &mut self.current {
            Some(existing) if existing.input_format() == chunk.format => existing,
            slot => slot.insert(Mono16kConverter::new(chunk.format)),
        };
        converter.push(&chunk.samples)
    }
}

fn mix_down_to_mono(interleaved_samples: &[f32], channels: u16) -> Vec<f32> {
    let channels = usize::from(channels.max(1));
    interleaved_samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// sin(πx) / (πx). x가 0이면 1.
fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONO_48K: AudioFormat = AudioFormat {
        sample_rate: 48_000,
        channels: 1,
    };

    fn sine_wave(frequency_hz: f64, sample_rate: u32, seconds: f64) -> Vec<f32> {
        let count = (f64::from(sample_rate) * seconds) as usize;
        (0..count)
            .map(|i| (2.0 * PI * frequency_hz * i as f64 / f64::from(sample_rate)).sin() as f32)
            .collect()
    }

    /// 소리의 평균적인 크기. 진폭 1인 사인파는 약 0.707.
    fn rms(samples: &[f32]) -> f32 {
        let sum_of_squares: f32 = samples.iter().map(|sample| sample * sample).sum();
        (sum_of_squares / samples.len() as f32).sqrt()
    }

    /// 시작 부분은 "시작 전은 무음" 가정의 영향을 받으므로 판정에서 뺀다.
    fn without_start(samples: &[f32]) -> &[f32] {
        &samples[200..]
    }

    #[test]
    fn stereo_is_averaged_into_mono() {
        let stereo_16k = AudioFormat {
            sample_rate: 16_000,
            channels: 2,
        };
        let mut converter = Mono16kConverter::new(stereo_16k);

        let output = converter.push(&[1.0, 0.0, 0.5, 0.5, -1.0, 1.0]);

        assert_eq!(output, [0.5, 0.5, 0.0]);
    }

    #[test]
    fn audio_already_at_16k_mono_passes_through_untouched() {
        let mono_16k = AudioFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let input = sine_wave(440.0, 16_000, 0.1);

        let output = Mono16kConverter::new(mono_16k).push(&input);

        assert_eq!(output, input);
    }

    #[test]
    fn one_second_of_48k_becomes_about_one_second_of_16k() {
        let output = Mono16kConverter::new(MONO_48K).push(&sine_wave(440.0, 48_000, 1.0));

        // 끝부분은 다음 조각을 기다리며 보류되므로 조금 모자란다.
        assert!(
            (15_900..=16_000).contains(&output.len()),
            "{}",
            output.len()
        );
    }

    #[test]
    fn a_voice_range_tone_keeps_its_loudness() {
        let output = Mono16kConverter::new(MONO_48K).push(&sine_wave(440.0, 48_000, 1.0));

        let loudness = rms(without_start(&output));
        assert!((loudness - 0.707).abs() < 0.01, "rms = {loudness}");
    }

    #[test]
    fn a_tone_too_high_for_16k_is_filtered_out() {
        // 16kHz로는 8kHz까지만 담을 수 있다. 12kHz는 걸러져야 한다.
        let output = Mono16kConverter::new(MONO_48K).push(&sine_wave(12_000.0, 48_000, 1.0));

        let loudness = rms(without_start(&output));
        assert!(loudness < 0.01, "rms = {loudness}");
    }

    #[test]
    fn a_constant_signal_keeps_its_value() {
        let output = Mono16kConverter::new(MONO_48K).push(&vec![0.5; 48_000]);

        for sample in without_start(&output) {
            assert!((sample - 0.5).abs() < 1e-4, "sample = {sample}");
        }
    }

    #[test]
    fn chunk_converter_follows_a_format_change_mid_stream() {
        let mono_16k = AudioFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let stereo_16k = AudioFormat {
            sample_rate: 16_000,
            channels: 2,
        };
        let mut converter = ChunkConverter::default();

        let before = converter.push(&AudioChunk {
            format: mono_16k,
            samples: vec![0.25, 0.5],
        });
        let after = converter.push(&AudioChunk {
            format: stereo_16k,
            samples: vec![1.0, 0.0, 0.0, 1.0],
        });

        assert_eq!(before, [0.25, 0.5]);
        assert_eq!(after, [0.5, 0.5]);
    }

    #[test]
    fn splitting_the_input_differently_gives_the_same_output() {
        // 장치는 441프레임, 512프레임 등 제멋대로 잘라서 준다.
        let stereo_44k = AudioFormat {
            sample_rate: 44_100,
            channels: 2,
        };
        let input: Vec<f32> = sine_wave(300.0, 44_100, 0.5)
            .into_iter()
            .flat_map(|sample| [sample, sample])
            .collect();

        let all_at_once = Mono16kConverter::new(stereo_44k).push(&input);

        let mut converter = Mono16kConverter::new(stereo_44k);
        let in_small_pieces: Vec<f32> = input
            .chunks(2 * 441)
            .flat_map(|piece| converter.push(piece))
            .collect();

        assert_eq!(in_small_pieces, all_at_once);
    }
}
