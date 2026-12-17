//! 실시간 받아쓰기: 오디오 소스에서 나오는 소리를 발화 단위의 글로 바꿔 계속 내보낸다.
//!
//! 흐름은 다음과 같다.
//!
//! ```text
//! 오디오 소스(여러 개) ──조각──▶ [작업 스레드 하나]
//!                                 소스별로: 16kHz 모노 변환 → 발화 분할
//!                                 공통:     받아쓰기 → on_event(발화)
//! ```
//!
//! 캡처 스레드는 소리 조각을 채널에 넣기만 하고 곧바로 돌아간다. 오래 걸리는 받아쓰기는
//! 작업 스레드 하나가 순서대로 처리하므로, 받아쓰기가 밀려도 소리를 놓치지 않는다.

use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::audio::mono16k::{ChunkConverter, TARGET_SAMPLE_RATE};
use crate::audio::{AudioChunk, AudioOrigin};
use crate::echo_filter::EchoFilter;
use crate::ports::{
    AudioError, AudioSource, Language, RunningCapture, SpeechDetector, TranscribeError, Transcriber,
};
use crate::segmenter::{Segmenter, SpeechSegment};

/// 받아쓴 발화 하나.
#[derive(Debug, Clone, PartialEq)]
pub struct Utterance {
    /// 1부터 차례로 붙는 번호. 나중에 번역 결과를 이 발화에 연결하는 데 쓴다.
    pub id: u64,
    pub origin: AudioOrigin,
    pub text: String,
    pub language: Language,
    /// 받아쓰기를 시작하고 얼마 뒤에 이 말이 시작됐는지.
    pub started_after: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TranscriptionEvent {
    Heard(Utterance),
    /// 발화 하나를 받아쓰지 못했다. 받아쓰기는 계속된다.
    Failed {
        origin: AudioOrigin,
        error: TranscribeError,
    },
}

/// 받아쓰기 방식에 관한 선택.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TranscriptionOptions {
    /// 마이크가 스피커 소리를 다시 잡은 것으로 보이는 발화를 버릴지(`echo_filter` 참고).
    pub skip_microphone_echo: bool,
}

/// 진행 중인 실시간 받아쓰기.
pub struct LiveTranscription {
    captures: Vec<RunningCapture>,
    worker: JoinHandle<()>,
}

impl LiveTranscription {
    /// 모든 소스의 캡처를 시작한다. 발화가 받아써질 때마다 `on_event`가 작업 스레드에서 불린다.
    ///
    /// `new_detector`는 소스마다 한 번씩 불린다. 감지기는 배경 소음을 기억하므로
    /// 소스끼리 나눠 쓰면 안 된다.
    pub fn start(
        sources: Vec<(AudioOrigin, Box<dyn AudioSource>)>,
        new_detector: impl Fn() -> Box<dyn SpeechDetector>,
        transcriber: Box<dyn Transcriber>,
        options: TranscriptionOptions,
        on_event: impl FnMut(TranscriptionEvent) + Send + 'static,
    ) -> Result<Self, AudioError> {
        let (chunk_sender, chunk_receiver) = mpsc::channel();
        let mut captures = Vec::new();
        let mut tracks = Vec::new();
        for (origin, source) in sources {
            let sender = chunk_sender.clone();
            captures.push(source.start(Box::new(move |chunk| {
                // 작업 스레드가 이미 끝났다면 보낼 곳이 없다. 버려도 된다.
                let _ = sender.send((origin, chunk));
            }))?);
            tracks.push(Track::new(origin, new_detector()));
        }
        // 캡처들이 쥔 송신자만 남긴다. 캡처가 모두 멈추면 채널이 닫혀 작업 스레드가 끝난다.
        drop(chunk_sender);

        let worker = Worker {
            tracks,
            transcriber,
            on_event: Box::new(on_event),
            utterances_heard: 0,
            echo_filter: options.skip_microphone_echo.then(EchoFilter::default),
        };
        let worker = thread::Builder::new()
            .name("transcription".into())
            .spawn(move || worker.run(chunk_receiver))
            .map_err(|error| AudioError::CaptureFailed(error.to_string()))?;

        Ok(Self { captures, worker })
    }

    /// 캡처를 멈추고, 이미 받은 소리를 끝까지 받아쓴 뒤 돌아온다.
    /// 말하는 도중이었다면 거기까지를 마지막 발화로 내보낸다.
    pub fn finish(self) {
        drop(self.captures);
        // 작업 스레드가 패닉했더라도 여기서 할 수 있는 일은 없다. 이미 내보낸 발화는 유효하다.
        let _ = self.worker.join();
    }
}

/// 소스 하나의 소리가 발화로 잘리기까지의 상태.
struct Track {
    origin: AudioOrigin,
    converter: ChunkConverter,
    segmenter: Segmenter,
}

impl Track {
    fn new(origin: AudioOrigin, detector: Box<dyn SpeechDetector>) -> Self {
        Self {
            origin,
            converter: ChunkConverter::default(),
            segmenter: Segmenter::new(detector),
        }
    }
}

struct Worker {
    tracks: Vec<Track>,
    transcriber: Box<dyn Transcriber>,
    on_event: Box<dyn FnMut(TranscriptionEvent) + Send>,
    utterances_heard: u64,
    /// 마이크 메아리를 버리기로 한 경우에만 있다.
    echo_filter: Option<EchoFilter>,
}

impl Worker {
    fn run(mut self, chunks: Receiver<(AudioOrigin, AudioChunk)>) {
        // 모든 캡처가 멈춰 채널이 닫히면 반복이 끝난다.
        for (origin, chunk) in chunks {
            for segment in self.segments_completed_by(origin, &chunk) {
                self.transcribe(origin, segment);
            }
        }
        self.flush_speech_in_progress();
    }

    fn segments_completed_by(
        &mut self,
        origin: AudioOrigin,
        chunk: &AudioChunk,
    ) -> Vec<SpeechSegment> {
        let Some(track) = self.tracks.iter_mut().find(|track| track.origin == origin) else {
            return Vec::new();
        };
        let samples = track.converter.push(chunk);
        track.segmenter.push(&samples)
    }

    fn flush_speech_in_progress(&mut self) {
        let unfinished: Vec<(AudioOrigin, SpeechSegment)> = self
            .tracks
            .iter_mut()
            .filter_map(|track| Some((track.origin, track.segmenter.finish()?)))
            .collect();
        for (origin, segment) in unfinished {
            self.transcribe(origin, segment);
        }
    }

    fn transcribe(&mut self, origin: AudioOrigin, segment: SpeechSegment) {
        if self.is_microphone_echo(origin, &segment) {
            return;
        }
        let transcription = match self.transcriber.transcribe(&segment.samples) {
            Ok(transcription) => transcription,
            Err(error) => {
                (self.on_event)(TranscriptionEvent::Failed { origin, error });
                return;
            }
        };
        let text = transcription.text.trim();
        if !is_spoken_words(text) {
            return;
        }
        self.utterances_heard += 1;
        (self.on_event)(TranscriptionEvent::Heard(Utterance {
            id: self.utterances_heard,
            origin,
            text: text.to_string(),
            language: transcription.language,
            started_after: Duration::from_secs_f64(
                segment.start_sample as f64 / f64::from(TARGET_SAMPLE_RATE),
            ),
        }));
    }
}

impl Worker {
    /// 이 발화가 스피커 소리를 마이크가 다시 잡은 것인지 본다.
    /// 시스템 오디오 발화라면 메아리 판단에 쓰도록 기억해 둔다.
    fn is_microphone_echo(&mut self, origin: AudioOrigin, segment: &SpeechSegment) -> bool {
        let Some(echo_filter) = &mut self.echo_filter else {
            return false;
        };
        match origin {
            AudioOrigin::SystemAudio => {
                echo_filter.system_spoke(segment.range());
                false
            }
            AudioOrigin::Microphone => {
                let system_speaking_since = self
                    .tracks
                    .iter()
                    .find(|track| track.origin == AudioOrigin::SystemAudio)
                    .and_then(|track| track.segmenter.speech_in_progress_since());
                echo_filter.is_echo(&segment.range(), system_speaking_since)
            }
        }
    }
}

/// 받아쓴 글이 실제로 한 말인지 본다.
///
/// Whisper는 말이 없는 소리에 대해 빈 글이나 `[BLANK_AUDIO]`, `(music)`, `*laughs*` 같은
/// 설명을 내놓는다. 이런 것은 자막이나 회의록에 넣지 않는다.
fn is_spoken_words(text: &str) -> bool {
    const ANNOTATION_MARKS: [(char, char); 3] = [('[', ']'), ('(', ')'), ('*', '*')];
    let is_annotation = ANNOTATION_MARKS
        .iter()
        .any(|&(open, close)| text.len() >= 2 && text.starts_with(open) && text.ends_with(close));
    !text.is_empty() && !is_annotation
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::audio::AudioFormat;
    use crate::ports::Transcription;
    use crate::testing::{FakeAudioSource, FakeTranscriber, LoudIsSpeech};

    const MONO_16K: AudioFormat = AudioFormat {
        sample_rate: 16_000,
        channels: 1,
    };

    fn silence(seconds: f32) -> AudioChunk {
        AudioChunk {
            format: MONO_16K,
            samples: vec![0.0; (16_000.0 * seconds) as usize],
        }
    }

    fn speech(seconds: f32) -> AudioChunk {
        AudioChunk {
            format: MONO_16K,
            samples: vec![1.0; (16_000.0 * seconds) as usize],
        }
    }

    fn source(chunks: Vec<AudioChunk>) -> Box<dyn AudioSource> {
        Box::new(FakeAudioSource::playing(chunks))
    }

    /// 받아쓰기를 처음부터 끝까지 돌리고, 나온 이벤트를 순서대로 돌려준다.
    fn transcribe_all(
        sources: Vec<(AudioOrigin, Box<dyn AudioSource>)>,
        transcriber: FakeTranscriber,
    ) -> Vec<TranscriptionEvent> {
        transcribe_all_with(sources, transcriber, KEEP_EVERYTHING)
    }

    const KEEP_EVERYTHING: TranscriptionOptions = TranscriptionOptions {
        skip_microphone_echo: false,
    };
    const SKIP_ECHO: TranscriptionOptions = TranscriptionOptions {
        skip_microphone_echo: true,
    };

    fn transcribe_all_with(
        sources: Vec<(AudioOrigin, Box<dyn AudioSource>)>,
        transcriber: FakeTranscriber,
        options: TranscriptionOptions,
    ) -> Vec<TranscriptionEvent> {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        LiveTranscription::start(
            sources,
            || Box::new(LoudIsSpeech),
            Box::new(transcriber),
            options,
            move |event| sink.lock().unwrap().push(event),
        )
        .unwrap()
        .finish();
        events.lock().unwrap().clone()
    }

    fn heard(
        id: u64,
        origin: AudioOrigin,
        text: &str,
        started_after_ms: u64,
    ) -> TranscriptionEvent {
        TranscriptionEvent::Heard(Utterance {
            id,
            origin,
            text: text.to_string(),
            language: Language::English,
            started_after: Duration::from_millis(started_after_ms),
        })
    }

    #[test]
    fn speech_followed_by_a_pause_becomes_an_utterance() {
        let audio = source(vec![silence(1.0), speech(2.0), silence(1.0)]);

        let events = transcribe_all(
            vec![(AudioOrigin::SystemAudio, audio)],
            FakeTranscriber::saying(&["Let's get started."]),
        );

        // 말은 1초에 시작했고, 발화에는 그 직전 0.2초가 함께 담긴다.
        assert_eq!(
            events,
            [heard(
                1,
                AudioOrigin::SystemAudio,
                "Let's get started.",
                800
            )]
        );
    }

    #[test]
    fn each_pause_separated_stretch_of_speech_gets_the_next_number() {
        let audio = source(vec![speech(1.0), silence(1.0), speech(1.0), silence(1.0)]);

        let events = transcribe_all(
            vec![(AudioOrigin::SystemAudio, audio)],
            FakeTranscriber::saying(&["First.", "Second."]),
        );

        assert_eq!(
            events,
            [
                heard(1, AudioOrigin::SystemAudio, "First.", 0),
                heard(2, AudioOrigin::SystemAudio, "Second.", 1800),
            ]
        );
    }

    #[test]
    fn utterances_keep_the_origin_of_their_source() {
        let them = source(vec![speech(1.0), silence(1.0)]);
        let me = source(vec![speech(1.0), silence(1.0)]);

        let events = transcribe_all(
            vec![
                (AudioOrigin::SystemAudio, them),
                (AudioOrigin::Microphone, me),
            ],
            FakeTranscriber::saying(&["How are you?", "Fine, thanks."]),
        );

        assert_eq!(
            events,
            [
                heard(1, AudioOrigin::SystemAudio, "How are you?", 0),
                heard(2, AudioOrigin::Microphone, "Fine, thanks.", 0),
            ]
        );
    }

    #[test]
    fn the_microphone_picking_up_the_speakers_is_not_transcribed_twice() {
        // 상대방이 1초부터 3초까지 말했고, 스피커로 나온 그 소리를 마이크도 잡았다.
        let them = source(vec![silence(1.0), speech(2.0), silence(1.0)]);
        let echo = source(vec![silence(1.0), speech(2.0), silence(1.0)]);
        // 받아쓰기가 한 번만 요청되어야 한다. 두 번 요청하면 가짜가 패닉한다.
        let transcriber = FakeTranscriber::saying(&["How are you?"]);

        let events = transcribe_all_with(
            vec![
                (AudioOrigin::SystemAudio, them),
                (AudioOrigin::Microphone, echo),
            ],
            transcriber,
            SKIP_ECHO,
        );

        assert_eq!(
            events,
            [heard(1, AudioOrigin::SystemAudio, "How are you?", 800)]
        );
    }

    #[test]
    fn my_reply_after_they_finish_is_kept_even_when_skipping_echo() {
        let them = source(vec![speech(1.0), silence(4.0)]);
        // 상대방 말이 끝나고 1초 뒤에 내가 대답했다.
        let me = source(vec![silence(2.0), speech(1.0), silence(1.0)]);

        let events = transcribe_all_with(
            vec![
                (AudioOrigin::SystemAudio, them),
                (AudioOrigin::Microphone, me),
            ],
            FakeTranscriber::saying(&["How are you?", "Fine, thanks."]),
            SKIP_ECHO,
        );

        assert_eq!(
            events,
            [
                heard(1, AudioOrigin::SystemAudio, "How are you?", 0),
                heard(2, AudioOrigin::Microphone, "Fine, thanks.", 1800),
            ]
        );
    }

    #[test]
    fn speech_still_in_progress_when_finishing_is_not_lost() {
        let audio = source(vec![speech(1.0)]);

        let events = transcribe_all(
            vec![(AudioOrigin::Microphone, audio)],
            FakeTranscriber::saying(&["I was just saying"]),
        );

        assert_eq!(
            events,
            [heard(1, AudioOrigin::Microphone, "I was just saying", 0)]
        );
    }

    #[test]
    fn the_transcriber_gets_16k_mono_whatever_the_device_format() {
        let stereo_48k = AudioFormat {
            sample_rate: 48_000,
            channels: 2,
        };
        let two_seconds_of_speech = AudioChunk {
            format: stereo_48k,
            samples: vec![1.0; 2 * 2 * 48_000],
        };
        let transcriber = FakeTranscriber::saying(&["Hello."]);
        let heard_lengths = transcriber.heard_lengths();

        transcribe_all(
            vec![(
                AudioOrigin::SystemAudio,
                source(vec![two_seconds_of_speech]),
            )],
            transcriber,
        );

        let lengths = heard_lengths.lock().unwrap().clone();
        assert_eq!(lengths.len(), 1);
        // 16kHz로 2초면 32,000샘플. 변환기가 끝부분 조금을 보류한다.
        assert!((31_500..=32_000).contains(&lengths[0]), "{}", lengths[0]);
    }

    #[test]
    fn a_failed_transcription_is_reported_and_the_next_one_still_works() {
        let audio = source(vec![speech(1.0), silence(1.0), speech(1.0), silence(1.0)]);
        let transcriber = FakeTranscriber::returning(vec![
            Err(TranscribeError("모델 오류".into())),
            Ok(Transcription {
                text: "Still here.".into(),
                language: Language::English,
            }),
        ]);

        let events = transcribe_all(vec![(AudioOrigin::SystemAudio, audio)], transcriber);

        assert_eq!(
            events,
            [
                TranscriptionEvent::Failed {
                    origin: AudioOrigin::SystemAudio,
                    error: TranscribeError("모델 오류".into()),
                },
                heard(1, AudioOrigin::SystemAudio, "Still here.", 1800),
            ]
        );
    }

    #[test]
    fn non_speech_results_are_dropped_without_using_up_a_number() {
        let audio = source(vec![
            speech(1.0),
            silence(1.0),
            speech(1.0),
            silence(1.0),
            speech(1.0),
            silence(1.0),
        ]);

        let events = transcribe_all(
            vec![(AudioOrigin::SystemAudio, audio)],
            FakeTranscriber::saying(&[" [BLANK_AUDIO] ", "   ", " Real words. "]),
        );

        // 세 번째 말은 4초에 시작했다.
        assert_eq!(
            events,
            [heard(1, AudioOrigin::SystemAudio, "Real words.", 3800)]
        );
    }

    #[test]
    fn recognizes_what_counts_as_spoken_words() {
        assert!(is_spoken_words("Hello."));
        assert!(is_spoken_words("(laughs) That's funny."));
        assert!(!is_spoken_words(""));
        assert!(!is_spoken_words("[BLANK_AUDIO]"));
        assert!(!is_spoken_words("(music)"));
        assert!(!is_spoken_words("*sighs*"));
    }

    #[test]
    fn nothing_starts_if_any_source_cannot_start() {
        let working = source(vec![speech(1.0)]);
        let broken: Box<dyn AudioSource> = Box::new(FakeAudioSource::failing(
            AudioError::DeviceNotFound("마이크".into()),
        ));

        let result = LiveTranscription::start(
            vec![
                (AudioOrigin::SystemAudio, working),
                (AudioOrigin::Microphone, broken),
            ],
            || Box::new(LoudIsSpeech),
            Box::new(FakeTranscriber::saying(&[])),
            KEEP_EVERYTHING,
            |_| panic!("시작하지 못했는데 이벤트가 나왔다"),
        );

        assert_eq!(
            result.err(),
            Some(AudioError::DeviceNotFound("마이크".into()))
        );
    }
}
