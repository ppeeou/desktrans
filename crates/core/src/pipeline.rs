//! 실시간 받아쓰기: 오디오 소스에서 나오는 소리를 글로 바꿔 계속 내보낸다.
//!
//! ```text
//! 오디오 소스(여러 개) ──조각──▶ [작업 스레드 하나]
//!                                 소스별로: 16kHz 모노 변환 → 발화 분할
//!                                 공통:     받아쓰기 → 절 확정 → on_event
//! ```
//!
//! 캡처 스레드는 소리 조각을 채널에 넣기만 하고 곧바로 돌아간다. 오래 걸리는 받아쓰기는
//! 작업 스레드 하나가 순서대로 처리하므로, 받아쓰기가 밀려도 소리를 놓치지 않는다.
//!
//! 받아쓰기는 두 때에 한다.
//! - **말하는 도중**(`interim_every`를 준 경우): 일정 간격마다 지금까지의 발화를 다시 받아써서
//!   확정할 수 있는 절은 바로 내보내고, 나머지는 "아직 바뀔 수 있는 글"로 알린다.
//!   말이 끝나기를 기다리지 않으므로 자막이 몇 초 안에 나온다(`clause_committer` 참고).
//! - **말이 끝났을 때**: 발화 전체를 마지막으로 받아써서 남은 부분을 모두 내보낸다.
//!
//! 절 단위로 나간 것은 문장이 끝나면 한 문장으로 합친다(`sentence_merger` 참고).
//!
//! 받아쓰기가 느려 소리가 계속 밀리면 그 사실도 알린다(`lag_monitor` 참고).

use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::audio::mono16k::{ChunkConverter, TARGET_SAMPLE_RATE};
use crate::audio::{AudioChunk, AudioOrigin};
use crate::clause_committer::{Clause, ClauseCommitter};
use crate::echo_filter::EchoFilter;
use crate::lag_monitor::{LagMonitor, PaceChange};
use crate::ports::{
    AudioError, AudioSource, Language, RunningCapture, SpeechDetector, TranscribeError, Transcriber,
};
use crate::segmenter::{Segmenter, SpeechSegment};
use crate::sentence_merger::{Merge, SentenceMerger};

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
    /// 확정된 말. 이후로 바뀌지 않는다.
    Heard(Utterance),
    /// 문장이 끝나서, 앞서 나간 절들(`replaced_ids`)을 한 문장(`sentence`)으로 합친다.
    /// 절마다 따로 번역했던 것을 문장 전체로 다시 번역할 수 있게 한다.
    Merged {
        replaced_ids: Vec<u64>,
        sentence: Utterance,
    },
    /// 말하는 중이라 아직 바뀔 수 있는 글. 같은 소스의 직전 `Interim`을 대신한다.
    /// 빈 글이면 "지금은 확정을 기다리는 글이 없다"는 뜻이다.
    Interim { origin: AudioOrigin, text: String },
    /// 발화 하나를 받아쓰지 못했다. 받아쓰기는 계속된다.
    Failed {
        origin: AudioOrigin,
        error: TranscribeError,
    },
    /// 받아쓰기가 소리를 따라가지 못해 자막이 늦어지고 있다.
    FallingBehind,
    /// 다시 소리를 따라가고 있다. 앞선 `FallingBehind`를 거둔다.
    CaughtUp,
}

/// 받아쓰기 방식에 관한 선택.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TranscriptionOptions {
    /// 마이크가 스피커 소리를 다시 잡은 것으로 보이는 발화를 버릴지(`echo_filter` 참고).
    pub skip_microphone_echo: bool,
    /// 말하는 도중에 얼마마다 중간 받아쓰기를 할지. `None`이면 말이 끝났을 때만 받아쓴다.
    pub interim_every: Option<Duration>,
    /// 받아쓰기가 소리를 따라가지 못하면 알릴지.
    /// 실제 시간을 재므로, 소리를 한꺼번에 밀어 넣는 테스트에서는 끈다.
    pub report_lag: bool,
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
                let _ = sender.send(Arrival {
                    origin,
                    chunk,
                    at: Instant::now(),
                });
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
            interim_step: options.interim_every.map(samples_in),
            lag: options.report_lag.then(LagMonitor::default),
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

/// 캡처 스레드가 작업 스레드에 넘기는 소리 조각.
struct Arrival {
    origin: AudioOrigin,
    chunk: AudioChunk,
    /// 조각이 도착한 때. 처리되기까지 얼마나 기다렸는지 재는 데 쓴다.
    at: Instant,
}

/// 소스 하나의 소리가 글이 되기까지의 상태.
struct Track {
    origin: AudioOrigin,
    converter: ChunkConverter,
    segmenter: Segmenter,
    /// 지금 발화에서 어디까지 확정했는지.
    committer: ClauseCommitter,
    /// 아직 끝나지 않은 문장의 절들.
    sentences: SentenceMerger,
    /// 지금 발화가 이 길이(샘플 수)가 되면 다음 중간 받아쓰기를 한다.
    next_interim_at: usize,
    /// 화면에 마지막으로 알린 "아직 바뀔 수 있는 글". 같은 글을 거듭 알리지 않으려고 기억한다.
    shown_pending: String,
}

impl Track {
    fn new(origin: AudioOrigin, detector: Box<dyn SpeechDetector>) -> Self {
        Self {
            origin,
            converter: ChunkConverter::default(),
            segmenter: Segmenter::new(detector),
            committer: ClauseCommitter::default(),
            sentences: SentenceMerger::default(),
            next_interim_at: 0,
            shown_pending: String::new(),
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
    /// 중간 받아쓰기의 간격(샘플 수). 중간 받아쓰기를 하지 않으면 없다.
    interim_step: Option<usize>,
    /// 소리를 따라가지 못하면 알리기로 한 경우에만 있다.
    lag: Option<LagMonitor>,
}

impl Worker {
    fn run(mut self, arrivals: Receiver<Arrival>) {
        // 모든 캡처가 멈춰 채널이 닫히면 반복이 끝난다.
        for arrival in arrivals {
            self.notice_lag(arrival.at.elapsed(), &arrival.chunk);
            self.hear(arrival.origin, &arrival.chunk);
        }
        self.finish_speech_in_progress();
    }

    /// 방금 꺼낸 조각이 얼마나 기다렸는지 보고, 뒤처지기 시작했거나 따라잡았으면 알린다.
    fn notice_lag(&mut self, waited: Duration, chunk: &AudioChunk) {
        let Some(lag) = &mut self.lag else {
            return;
        };
        match lag.observe(waited, chunk.duration()) {
            Some(PaceChange::FellBehind) => (self.on_event)(TranscriptionEvent::FallingBehind),
            Some(PaceChange::CaughtUp) => (self.on_event)(TranscriptionEvent::CaughtUp),
            None => {}
        }
    }

    fn hear(&mut self, origin: AudioOrigin, chunk: &AudioChunk) {
        let Some(index) = self.tracks.iter().position(|track| track.origin == origin) else {
            return;
        };
        let track = &mut self.tracks[index];
        let samples = track.converter.push(chunk);
        for finished in track.segmenter.push(&samples) {
            self.finish_utterance(index, finished);
        }
        self.transcribe_speech_in_progress(index);
    }

    fn finish_speech_in_progress(&mut self) {
        for index in 0..self.tracks.len() {
            if let Some(unfinished) = self.tracks[index].segmenter.finish() {
                self.finish_utterance(index, unfinished);
            }
        }
    }

    /// 말하는 도중의 받아쓰기. 지난번 이후로 소리가 충분히 더 쌓였을 때만 한다.
    fn transcribe_speech_in_progress(&mut self, index: usize) {
        let Some(step) = self.interim_step else {
            return;
        };
        let track = &self.tracks[index];
        let Some(speech) = track.segmenter.speech_in_progress() else {
            return;
        };
        let heard = speech.samples.len();
        if heard < track.next_interim_at.max(step) {
            return;
        }
        let is_echo =
            track.origin == AudioOrigin::Microphone && self.overlaps_system_speech(&speech.range());
        if is_echo {
            return;
        }

        let started = Instant::now();
        let transcription = self.transcriber.transcribe(speech.samples);
        // 받아쓰기가 느린 PC에서는 간격을 벌린다. 그러지 않으면 소리가 들어오는 속도를
        // 받아쓰기가 따라가지 못해 자막이 점점 늦어진다.
        let catch_up = samples_in(started.elapsed()) * 2;
        let start_sample = speech.start_sample;

        let track = &mut self.tracks[index];
        track.next_interim_at = heard + step.max(catch_up);
        // 중간 받아쓰기의 실패는 알리지 않는다. 말이 끝났을 때의 받아쓰기가 다시 시도한다.
        let Ok(transcription) = transcription else {
            return;
        };
        let progress = track
            .committer
            .interim(spoken_words(&transcription.text), heard as u64);
        for clause in progress.clauses {
            self.report_heard(index, start_sample, clause, transcription.language);
        }
        self.report_pending(index, progress.pending);
    }

    /// 말이 끝난 발화를 마지막으로 받아써서 남은 부분을 모두 내보낸다.
    fn finish_utterance(&mut self, index: usize, segment: SpeechSegment) {
        let origin = self.tracks[index].origin;
        self.tracks[index].next_interim_at = 0;

        let is_echo = match origin {
            AudioOrigin::SystemAudio => {
                if let Some(echo_filter) = &mut self.echo_filter {
                    echo_filter.system_spoke(segment.range());
                }
                false
            }
            AudioOrigin::Microphone => self.overlaps_system_speech(&segment.range()),
        };

        let transcript = if is_echo {
            String::new()
        } else {
            match self.transcriber.transcribe(&segment.samples) {
                Ok(transcription) => {
                    let heard = segment.samples.len() as u64;
                    let clauses = self.tracks[index]
                        .committer
                        .finish(spoken_words(&transcription.text), heard);
                    for clause in clauses {
                        self.report_heard(
                            index,
                            segment.start_sample,
                            clause,
                            transcription.language,
                        );
                    }
                    transcription.text
                }
                Err(error) => {
                    (self.on_event)(TranscriptionEvent::Failed { origin, error });
                    String::new()
                }
            }
        };
        // 받아쓰지 않았거나 실패한 경우에도 다음 발화가 깨끗한 상태에서 시작하게 한다.
        if transcript.is_empty() {
            self.tracks[index].committer = ClauseCommitter::default();
        }
        // 말이 멈췄으니, 문장부호가 없었더라도 지금까지의 절들을 한 문장으로 본다.
        if let Some(merge) = self.tracks[index].sentences.utterance_ended() {
            self.report_merged(index, merge);
        }
        self.report_pending(index, String::new());
    }

    fn report_heard(
        &mut self,
        index: usize,
        utterance_start_sample: u64,
        clause: Clause,
        language: Language,
    ) {
        let started_at_sample = utterance_start_sample + clause.started_at_sample;
        let utterance = Utterance {
            id: self.next_utterance_id(),
            origin: self.tracks[index].origin,
            text: clause.text,
            language,
            started_after: Duration::from_secs_f64(
                started_at_sample as f64 / f64::from(TARGET_SAMPLE_RATE),
            ),
        };
        let merge = self.tracks[index].sentences.clause_heard(&utterance);
        (self.on_event)(TranscriptionEvent::Heard(utterance));
        if let Some(merge) = merge {
            self.report_merged(index, merge);
        }
    }

    /// 문장이 끝나 절들을 한 문장으로 합쳤음을 알린다.
    fn report_merged(&mut self, index: usize, merge: Merge) {
        let sentence = Utterance {
            id: self.next_utterance_id(),
            origin: self.tracks[index].origin,
            text: merge.text,
            language: merge.language,
            started_after: merge.started_after,
        };
        (self.on_event)(TranscriptionEvent::Merged {
            replaced_ids: merge.replaced_ids,
            sentence,
        });
    }

    fn next_utterance_id(&mut self) -> u64 {
        self.utterances_heard += 1;
        self.utterances_heard
    }

    /// 아직 바뀔 수 있는 글이 달라졌으면 알린다.
    fn report_pending(&mut self, index: usize, pending: String) {
        let track = &mut self.tracks[index];
        if self.interim_step.is_none() || track.shown_pending == pending {
            return;
        }
        track.shown_pending = pending.clone();
        (self.on_event)(TranscriptionEvent::Interim {
            origin: track.origin,
            text: pending,
        });
    }

    /// 이 구간 동안 시스템 오디오에서도 말소리가 났는지.
    /// 마이크 발화가 그렇다면 스피커 소리를 다시 잡은 메아리로 본다.
    fn overlaps_system_speech(&self, range: &std::ops::Range<u64>) -> bool {
        let Some(echo_filter) = &self.echo_filter else {
            return false;
        };
        let system_speaking_since = self
            .tracks
            .iter()
            .find(|track| track.origin == AudioOrigin::SystemAudio)
            .and_then(|track| track.segmenter.speech_in_progress())
            .map(|speech| speech.start_sample);
        echo_filter.is_echo(range, system_speaking_since)
    }
}

/// 이 시간 동안의 소리가 몇 샘플인지.
fn samples_in(duration: Duration) -> usize {
    (duration.as_secs_f64() * f64::from(TARGET_SAMPLE_RATE)) as usize
}

/// 받아쓴 글에서 실제로 한 말만 남긴다. 말이 아니면 빈 글.
fn spoken_words(transcript: &str) -> &str {
    let text = transcript.trim();
    if is_spoken_words(text) { text } else { "" }
}

/// 받아쓴 글이 실제로 한 말인지 본다.
///
/// Whisper는 말이 없는 소리에 대해 빈 글, 문장부호뿐인 글("."), 또는 `[BLANK_AUDIO]`,
/// `(music)`, `*laughs*` 같은 설명을 내놓는다. 이런 것은 자막이나 회의록에 넣지 않는다.
fn is_spoken_words(text: &str) -> bool {
    const ANNOTATION_MARKS: [(char, char); 3] = [('[', ']'), ('(', ')'), ('*', '*')];
    let is_annotation = ANNOTATION_MARKS
        .iter()
        .any(|&(open, close)| text.len() >= 2 && text.starts_with(open) && text.ends_with(close));
    let has_a_letter_or_digit = text.chars().any(char::is_alphanumeric);
    has_a_letter_or_digit && !is_annotation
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

    /// 말이 끝났을 때만 받아쓰는, 가장 단순한 방식.
    const KEEP_EVERYTHING: TranscriptionOptions = TranscriptionOptions {
        skip_microphone_echo: false,
        interim_every: None,
        report_lag: false,
    };
    const SKIP_ECHO: TranscriptionOptions = TranscriptionOptions {
        skip_microphone_echo: true,
        interim_every: None,
        report_lag: false,
    };
    /// 말하는 도중에도 1초마다 받아쓰는 방식.
    const STREAMING: TranscriptionOptions = TranscriptionOptions {
        skip_microphone_echo: true,
        interim_every: Some(Duration::from_secs(1)),
        report_lag: false,
    };

    fn interim(origin: AudioOrigin, text: &str) -> TranscriptionEvent {
        TranscriptionEvent::Interim {
            origin,
            text: text.to_string(),
        }
    }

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
        let audio = source(vec![silence(1.0), speech(2.0), silence(1.5)]);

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
        let audio = source(vec![speech(1.0), silence(1.5), speech(1.0), silence(1.5)]);

        let events = transcribe_all(
            vec![(AudioOrigin::SystemAudio, audio)],
            FakeTranscriber::saying(&["First.", "Second."]),
        );

        assert_eq!(
            events,
            [
                heard(1, AudioOrigin::SystemAudio, "First.", 0),
                heard(2, AudioOrigin::SystemAudio, "Second.", 2300),
            ]
        );
    }

    #[test]
    fn utterances_keep_the_origin_of_their_source() {
        let them = source(vec![speech(1.0), silence(1.5)]);
        let me = source(vec![speech(1.0), silence(1.5)]);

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
        let them = source(vec![silence(1.0), speech(2.0), silence(1.5)]);
        let echo = source(vec![silence(1.0), speech(2.0), silence(1.5)]);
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
        let me = source(vec![silence(2.0), speech(1.0), silence(1.5)]);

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
    fn while_someone_keeps_talking_finished_clauses_come_out_without_waiting_for_a_pause() {
        // 3초 동안 쉬지 않고 말한 뒤 멈춘다. 1초마다 중간 받아쓰기, 멈춘 뒤 마지막 받아쓰기.
        let audio = source(vec![speech(1.0), speech(1.0), speech(1.0), silence(1.5)]);
        let transcriber = FakeTranscriber::saying(&[
            "Good morning.",
            "Good morning everyone. Let's",
            "Good morning everyone. Let's get started with",
            "Good morning everyone. Let's get started with the meeting.",
        ]);

        let events = transcribe_all_with(
            vec![(AudioOrigin::SystemAudio, audio)],
            transcriber,
            STREAMING,
        );

        let them = AudioOrigin::SystemAudio;
        assert_eq!(
            events,
            [
                interim(them, "Good morning."),
                interim(them, "Good morning everyone. Let's"),
                // 말이 아직 이어지는 3초 시점에 첫 문장이 확정된다.
                heard(1, them, "Good morning everyone.", 0),
                interim(them, "Let's get started with"),
                // 말이 끝나고 나머지가 확정된다. 이 절은 3초쯤에 시작했다.
                heard(2, them, "Let's get started with the meeting.", 3000),
                interim(them, ""),
            ]
        );
    }

    #[test]
    fn clauses_of_one_sentence_are_merged_when_the_sentence_ends() {
        let audio = source(vec![speech(1.0), speech(1.0), speech(1.0), silence(1.5)]);
        let transcriber = FakeTranscriber::saying(&[
            "We will ship the new release on Friday morning because",
            "We will ship the new release on Friday morning because the tests",
            "We will ship the new release on Friday morning because the tests all passed",
            "We will ship the new release on Friday morning because the tests all passed.",
        ]);

        let events = transcribe_all_with(
            vec![(AudioOrigin::SystemAudio, audio)],
            transcriber,
            STREAMING,
        );

        let them = AudioOrigin::SystemAudio;
        assert_eq!(
            events,
            [
                interim(them, "We will ship the new release on Friday morning because"),
                // 말하는 도중(2초): 접속사 앞에서 끊긴 절이 먼저 나간다.
                heard(1, them, "We will ship the new release on Friday morning", 0),
                interim(them, "because the tests"),
                interim(them, "because the tests all passed"),
                // 말이 끝남: 나머지 절이 나가고,
                heard(2, them, "because the tests all passed.", 2000),
                // 문장이 끝났으므로 두 절이 한 문장으로 합쳐진다.
                TranscriptionEvent::Merged {
                    replaced_ids: vec![1, 2],
                    sentence: Utterance {
                        id: 3,
                        origin: them,
                        text: "We will ship the new release on Friday morning because the tests all passed."
                            .into(),
                        language: Language::English,
                        started_after: Duration::ZERO,
                    },
                },
                interim(them, ""),
            ]
        );
    }

    #[test]
    fn interim_transcripts_that_are_not_speech_show_nothing() {
        let audio = source(vec![speech(1.0), silence(1.5)]);
        let transcriber = FakeTranscriber::saying(&["[BLANK_AUDIO]", "(music)"]);

        let events = transcribe_all_with(
            vec![(AudioOrigin::SystemAudio, audio)],
            transcriber,
            STREAMING,
        );

        assert_eq!(events, []);
    }

    #[test]
    fn a_failed_interim_transcript_is_quietly_retried_later() {
        let audio = source(vec![speech(1.0), speech(1.0), silence(1.5)]);
        let transcriber = FakeTranscriber::returning(vec![
            Err(TranscribeError("일시적 오류".into())),
            Ok(Transcription {
                text: "Good morning".into(),
                language: Language::English,
            }),
            Ok(Transcription {
                text: "Good morning.".into(),
                language: Language::English,
            }),
        ]);

        let events = transcribe_all_with(
            vec![(AudioOrigin::SystemAudio, audio)],
            transcriber,
            STREAMING,
        );

        let them = AudioOrigin::SystemAudio;
        assert_eq!(
            events,
            [
                interim(them, "Good morning"),
                heard(1, them, "Good morning.", 0),
                interim(them, ""),
            ]
        );
    }

    #[test]
    fn microphone_echo_is_not_transcribed_even_midway() {
        let them = source(vec![speech(1.0), speech(1.0), silence(1.5)]);
        let echo = source(vec![speech(1.0), speech(1.0), silence(1.5)]);
        // 시스템 오디오의 받아쓰기 3번(중간 2번 + 마지막)이 전부여야 한다.
        let transcriber = FakeTranscriber::saying(&["How", "How are", "How are you?"]);

        let events = transcribe_all_with(
            vec![
                (AudioOrigin::SystemAudio, them),
                (AudioOrigin::Microphone, echo),
            ],
            transcriber,
            STREAMING,
        );

        let origins_heard: Vec<AudioOrigin> = events
            .iter()
            .filter_map(|event| match event {
                TranscriptionEvent::Heard(utterance) => Some(utterance.origin),
                _ => None,
            })
            .collect();
        assert_eq!(origins_heard, [AudioOrigin::SystemAudio]);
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
        let audio = source(vec![speech(1.0), silence(1.5), speech(1.0), silence(1.5)]);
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
                heard(1, AudioOrigin::SystemAudio, "Still here.", 2300),
            ]
        );
    }

    #[test]
    fn non_speech_results_are_dropped_without_using_up_a_number() {
        let audio = source(vec![
            speech(1.0),
            silence(1.5),
            speech(1.0),
            silence(1.5),
            speech(1.0),
            silence(1.5),
        ]);

        let events = transcribe_all(
            vec![(AudioOrigin::SystemAudio, audio)],
            FakeTranscriber::saying(&[" [BLANK_AUDIO] ", "   ", " Real words. "]),
        );

        // 세 번째 말은 5초에 시작했고, 0.2초 앞에서부터 담겼다.
        assert_eq!(
            events,
            [heard(1, AudioOrigin::SystemAudio, "Real words.", 4800)]
        );
    }

    /// 첫 받아쓰기에서만 한참 멈추는 받아쓰기. PC에 비해 무거운 모델을 흉내 낸다.
    struct StallsOnce {
        stall: Option<Duration>,
    }

    impl Transcriber for StallsOnce {
        fn transcribe(&mut self, _samples: &[f32]) -> Result<Transcription, TranscribeError> {
            if let Some(stall) = self.stall.take() {
                thread::sleep(stall);
            }
            Ok(Transcription {
                text: "Hello.".into(),
                language: Language::English,
            })
        }
    }

    #[test]
    fn sound_left_waiting_behind_a_slow_transcription_is_reported_as_falling_behind() {
        // 첫 발화를 받아쓰는 3초 남짓 동안, 뒤따라온 10초 분량의 소리가 처리되지 못하고 기다린다.
        let audio = source(vec![speech(1.0), silence(1.5), silence(10.0)]);
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);

        LiveTranscription::start(
            vec![(AudioOrigin::SystemAudio, audio)],
            || Box::new(LoudIsSpeech),
            Box::new(StallsOnce {
                stall: Some(Duration::from_millis(3100)),
            }),
            TranscriptionOptions {
                report_lag: true,
                ..KEEP_EVERYTHING
            },
            move |event| sink.lock().unwrap().push(event),
        )
        .unwrap()
        .finish();

        assert_eq!(
            *events.lock().unwrap(),
            [
                heard(1, AudioOrigin::SystemAudio, "Hello.", 0),
                TranscriptionEvent::FallingBehind,
            ]
        );
    }

    #[test]
    fn sound_handled_right_away_is_never_reported_as_falling_behind() {
        let audio = source(vec![speech(1.0), silence(1.5), speech(1.0), silence(1.5)]);
        let watching_lag = TranscriptionOptions {
            report_lag: true,
            ..KEEP_EVERYTHING
        };

        let events = transcribe_all_with(
            vec![(AudioOrigin::SystemAudio, audio)],
            FakeTranscriber::saying(&["First.", "Second."]),
            watching_lag,
        );

        assert!(!events.contains(&TranscriptionEvent::FallingBehind));
    }

    #[test]
    fn recognizes_what_counts_as_spoken_words() {
        assert!(is_spoken_words("Hello."));
        assert!(is_spoken_words("(laughs) That's funny."));
        assert!(is_spoken_words("네."));
        assert!(!is_spoken_words(""));
        assert!(!is_spoken_words("."));
        assert!(!is_spoken_words("... ?"));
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
