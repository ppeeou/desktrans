//! 번역 켜기/끄기의 전체 절차를 실제 부품(모델 파일, Whisper, 오디오 장치, 디스크, 화면)에 연결한다.
//!
//! - 켜기: 자막 창 띄우기 → 모델 파일 확인(없으면 내려받기) → 모델 읽기 → 회의 시작(캡처,
//!   받아쓰기, 번역, 기록).
//! - 끄기: 회의 마무리(남은 소리 처리, 요약, 폴더 이름 정하기) → 자막 창 숨기기 → 결과를 요약
//!   창에 보여주기.
//!
//! 단계가 바뀔 때마다, 그리고 발화가 받아써지거나 번역될 때마다 화면에 이벤트를 보낸다.
//!
//! 상태 전이 규칙은 `ListeningSwitch`에, 회의 자체는 `desktrans_core::meeting`에 있다.
//! 여기는 그것들을 순서대로 부르기만 한다.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use desktrans_core::audio::AudioOrigin;
use desktrans_core::interpreter::InterpreterEvent;
use desktrans_core::meeting::{LiveMeeting, MeetingOutcome, MeetingParts};
use desktrans_core::pipeline::{TranscriptionEvent, TranscriptionOptions, Utterance};
use desktrans_core::settings::{LlmProvider, Settings};
use desktrans_core::speech_detector::EnergySpeechDetector;
use desktrans_core::summarize::SummaryOptions;
use desktrans_core::translate::TranslationEvent;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::adapters;
use crate::adapters::store_fs::FsMeetingStore;
use crate::adapters::system_clock::SystemClock;
use crate::adapters::whisper::WhisperTranscriber;
use crate::app_state::AppState;
use crate::launch_options::LaunchOptions;
use crate::listening_switch::ListeningSwitch;
use crate::whisper_models::{self, WhisperModels};
use crate::{tray, windows};

/// 화면에 보내는 이벤트 이름. 프런트엔드의 `lib/ipc.ts`와 맞춘다.
const STATUS_EVENT: &str = "listening-status";
const UTTERANCE_EVENT: &str = "utterance";
const INTERIM_EVENT: &str = "interim";
const UTTERANCES_MERGED_EVENT: &str = "utterances-merged";
const TRANSCRIPTION_FAILED_EVENT: &str = "transcription-failed";
const TRANSCRIPTION_PACE_EVENT: &str = "transcription-pace";
const TRANSLATION_EVENT: &str = "translation";
const TRANSLATION_FAILED_EVENT: &str = "translation-failed";
const MEETING_FINISHED_EVENT: &str = "meeting-finished";
const START_FAILED_EVENT: &str = "listening-failed";

/// 말하는 도중에 이 간격으로 다시 받아써서 자막을 앞당긴다.
const INTERIM_TRANSCRIPT_EVERY: Duration = Duration::from_secs(1);

/// 회의록 저장 폴더를 정하지 않았을 때, 문서 폴더 아래에 만드는 폴더의 이름.
const DEFAULT_OUTPUT_FOLDER: &str = "desktrans";

/// 받아쓴 낱말이 이보다 적으면 요약하지 않는다(대략 20초 분량의 말).
/// 내용이 거의 없는 기록을 받으면 모델이 없는 회의를 지어내기 때문이다.
const MIN_WORDS_TO_SUMMARIZE: usize = 40;

/// 로컬 모델이 한 번에 읽을 수 있다고 보는 회의록 분량(글자 수).
/// 이보다 긴 회의록은 구간으로 나눠 요약한다. Claude는 한 번에 읽으므로 나누지 않는다.
const LOCAL_MODEL_SECTION_CHARS: usize = 12_000;

/// 지금 번역이 어떤 상태인지. 화면에 그대로 보여준다.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ListeningStatus {
    #[default]
    Off,
    #[serde(rename_all = "camelCase")]
    DownloadingModel {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    LoadingModel,
    On,
    /// 끈 뒤에 남은 소리를 처리하고 요약을 쓰는 중.
    Finishing,
}

/// 끝난 회의의 결과. 요약 창에 그대로 보여준다.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FinishedMeeting {
    /// 받아쓴 말이 없어서 아무것도 남기지 않았다.
    NothingSaid,
    #[serde(rename_all = "camelCase")]
    Saved {
        folder_path: PathBuf,
        title: String,
        /// `요약.md`의 내용. 요약하지 못했으면 없다.
        summary: Option<String>,
        /// 요약하지 못한 이유. 이 경우에도 회의록은 저장되어 있다.
        summary_error: Option<String>,
    },
    /// 회의록을 저장하지 못했다.
    Failed { message: String },
}

/// 켜져 있는 동안 쥐고 있는 것.
pub struct OngoingMeeting {
    live: LiveMeeting,
    /// 회의 폴더가 만들어진 곳. 회의 도중 설정이 바뀌어도 같은 곳을 가리키도록 기억해 둔다.
    output_root: PathBuf,
}

pub type MeetingSwitch = ListeningSwitch<OngoingMeeting>;

/// 화면이 나중에 물어볼 수 있도록 기억해 두는 값들.
#[derive(Default)]
pub struct Remembered {
    status: Mutex<ListeningStatus>,
    last_meeting: Mutex<Option<FinishedMeeting>>,
}

impl Remembered {
    /// 가장 최근 상태. 나중에 열린 창이 현재 상태를 알 수 있게 한다.
    pub fn status(&self) -> ListeningStatus {
        lock(&self.status).clone()
    }

    /// 가장 최근에 끝난 회의. 요약 창이 열릴 때 보여준다.
    pub fn last_meeting(&self) -> Option<FinishedMeeting> {
        lock(&self.last_meeting).clone()
    }
}

/// 번역을 켠다. 이미 켜져 있거나 켜는 중이면 아무것도 하지 않는다.
/// 실패하면 사용자에게 보여줄 메시지를 돌려준다.
pub async fn turn_on(app: AppHandle) -> Result<(), String> {
    if !app.state::<MeetingSwitch>().begin_turning_on() {
        return Ok(());
    }
    // 준비 과정과 자막이 보이도록 자막 창부터 띄운다.
    show_overlay(&app);
    let meeting = match prepare_and_start(&app).await {
        Ok(meeting) => meeting,
        Err(message) => {
            app.state::<MeetingSwitch>().failed_to_turn_on();
            announce(&app, ListeningStatus::Off);
            // 트레이 메뉴에서 시작했을 때도 이유가 보이도록 자막 창에 알린다.
            // 자막 창은 숨기지 않는다. 거기서 이유를 읽고 다시 시도할 수 있다.
            let _ = app.emit(START_FAILED_EVENT, message.clone());
            return Err(message);
        }
    };
    match app.state::<MeetingSwitch>().turned_on(meeting) {
        Ok(()) => announce(&app, ListeningStatus::On),
        // 준비하는 동안 사용자가 꺼 버렸다. 방금 시작한 회의를 바로 마무리한다.
        Err(meeting) => {
            finish(&app, meeting).await;
            announce(&app, ListeningStatus::Off);
            hide_overlay(&app);
        }
    }
    Ok(())
}

/// 번역을 끈다. 회의를 마무리하고(요약 포함) 결과를 보여준 뒤 돌아온다.
pub async fn turn_off(app: AppHandle) {
    let Some(meeting) = app.state::<MeetingSwitch>().begin_turning_off() else {
        // 켜는 중이었다면 방금 취소됐다. 끄는 중이었다면 이미 진행 중인 마무리가 알릴 것이다.
        if app.state::<MeetingSwitch>().is_off() {
            announce(&app, ListeningStatus::Off);
            hide_overlay(&app);
        }
        return;
    };
    finish(&app, meeting).await;
    app.state::<MeetingSwitch>().turned_off();
    announce(&app, ListeningStatus::Off);
    hide_overlay(&app);
}

fn show_overlay(app: &AppHandle) {
    if let Err(error) = windows::show_without_focus(app, windows::OVERLAY_WINDOW) {
        eprintln!("자막 창을 열 수 없습니다: {error}");
    }
}

fn hide_overlay(app: &AppHandle) {
    if let Err(error) = windows::hide(app, windows::OVERLAY_WINDOW) {
        eprintln!("자막 창을 숨길 수 없습니다: {error}");
    }
}

/// 켜져 있으면 끄고, 꺼져 있으면 켠다. 트레이 메뉴처럼 결과를 기다리지 않는 곳에서 쓴다.
pub fn toggle(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if app.state::<MeetingSwitch>().is_off() {
            if let Err(message) = turn_on(app).await {
                eprintln!("번역을 켤 수 없습니다: {message}");
            }
        } else {
            turn_off(app).await;
        }
    });
}

/// 실행하자마자 번역을 켠다. `stop_after`가 있으면 그 시간 뒤에 끈다.
/// 개발·검증용 실행 옵션(`LaunchOptions`)을 위한 것이다.
pub fn listen_on_launch(app: &AppHandle, stop_after: Option<Duration>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(message) = turn_on(app.clone()).await {
            eprintln!("번역을 켤 수 없습니다: {message}");
            return;
        }
        if let Some(duration) = stop_after {
            let _ = tauri::async_runtime::spawn_blocking(move || thread::sleep(duration)).await;
            turn_off(app).await;
        }
    });
}

/// 회의록 저장 폴더. 설정에서 정하지 않았으면 `문서/desktrans`.
pub fn output_root(app: &AppHandle, settings: &Settings) -> Result<PathBuf, String> {
    if let Some(chosen) = &settings.output_dir {
        return Ok(chosen.clone());
    }
    let documents = app
        .path()
        .document_dir()
        .map_err(|error| format!("문서 폴더를 찾을 수 없습니다: {error}"))?;
    Ok(documents.join(DEFAULT_OUTPUT_FOLDER))
}

async fn prepare_and_start(app: &AppHandle) -> Result<OngoingMeeting, String> {
    let settings = app.state::<AppState>().settings();
    let output_root = output_root(app, &settings)?;

    let model = settings.whisper_model;
    if !app.state::<WhisperModels>().is_installed(model) {
        // 설정 창에서 이미 받고 있는 중이라면 진행률 없이 기다리게 된다.
        // 그동안에도 무엇을 기다리는지는 보이게 한다.
        announce(
            app,
            ListeningStatus::DownloadingModel {
                downloaded_bytes: 0,
                total_bytes: None,
            },
        );
    }
    let model_path = whisper_models::prepare(app, model, |progress| {
        announce(
            app,
            ListeningStatus::DownloadingModel {
                downloaded_bytes: progress.downloaded_bytes,
                total_bytes: progress.total_bytes,
            },
        );
    })
    .await?;
    // 여기서부터 번역이 꺼질 때까지 이 모델 파일을 지우지 못하게 한다.
    app.state::<WhisperModels>().started_using(model);
    whisper_models::announce_change(app);

    announce(app, ListeningStatus::LoadingModel);
    // 모델 읽기는 몇 초 걸리므로 화면이 멈추지 않도록 별도 스레드에서 한다.
    let transcriber =
        tauri::async_runtime::spawn_blocking(move || WhisperTranscriber::load(&model_path))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;

    let parts = MeetingParts {
        sources: adapters::audio_sources(
            &settings.audio,
            app.state::<LaunchOptions>().input_wav.as_deref(),
        ),
        new_detector: Box::new(|| Box::new(EnergySpeechDetector::default())),
        transcriber: Box::new(transcriber),
        transcription_options: TranscriptionOptions {
            skip_microphone_echo: settings.audio.skip_microphone_echo,
            interim_every: Some(INTERIM_TRANSCRIPT_EVERY),
            report_lag: true,
        },
        translator: adapters::llm_for(&settings.translation, &settings),
        store: Arc::new(FsMeetingStore::new(output_root.clone())),
        clock: Arc::new(SystemClock),
    };
    let app_for_events = app.clone();
    let live = LiveMeeting::start(parts, move |event| show(&app_for_events, event))
        .map_err(|error| error.to_string())?;
    Ok(OngoingMeeting { live, output_root })
}

/// 회의를 마무리하고 결과를 기억해 화면에 알린다.
async fn finish(app: &AppHandle, meeting: OngoingMeeting) {
    announce(app, ListeningStatus::Finishing);
    let settings = app.state::<AppState>().settings();
    let OngoingMeeting { live, output_root } = meeting;

    // 남은 소리를 받아쓰고 요약을 쓰는 데 시간이 걸리므로 화면이 멈추지 않게 별도 스레드에서 한다.
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let summarizer = adapters::llm_for(&settings.summary, &settings);
        let summary_options = SummaryOptions {
            max_section_chars: (settings.summary.provider == LlmProvider::Ollama)
                .then_some(LOCAL_MODEL_SECTION_CHARS),
            min_words: MIN_WORDS_TO_SUMMARIZE,
        };
        live.finish(summarizer.as_ref(), summary_options)
    })
    .await;

    let finished = match outcome {
        Ok(Ok(MeetingOutcome::NothingSaid)) => FinishedMeeting::NothingSaid,
        Ok(Ok(MeetingOutcome::Saved(saved))) => FinishedMeeting::Saved {
            folder_path: output_root.join(&saved.folder),
            title: saved.title,
            summary: saved.summary,
            summary_error: saved.summary_error.map(|error| error.to_string()),
        },
        Ok(Err(error)) => FinishedMeeting::Failed {
            message: error.to_string(),
        },
        Err(error) => FinishedMeeting::Failed {
            message: format!("회의를 마무리하다가 문제가 생겼습니다: {error}"),
        },
    };

    *lock(&app.state::<Remembered>().last_meeting) = Some(finished.clone());
    let has_something_to_show = finished != FinishedMeeting::NothingSaid;
    // 받을 창이 없으면 보낼 곳이 없을 뿐이다. 결과는 위에서 기억해 두었다.
    let _ = app.emit(MEETING_FINISHED_EVENT, finished);
    if has_something_to_show && let Err(error) = windows::show(app, windows::SUMMARY_WINDOW) {
        eprintln!("요약 창을 열 수 없습니다: {error}");
    }
}

/// 상태가 바뀌었음을 기억하고, 트레이 아이콘과 모든 창에 알린다.
fn announce(app: &AppHandle, status: ListeningStatus) {
    if status == ListeningStatus::Off {
        // 켜다가 실패했든 끝까지 마쳤든, 꺼지면 모델은 더 쓰이지 않는다.
        app.state::<WhisperModels>().stopped_using();
        whisper_models::announce_change(app);
    }
    *lock(&app.state::<Remembered>().status) = status.clone();
    tray::reflect(app, &status);
    // 받을 창이 없으면 보낼 곳이 없을 뿐이다. 상태는 위에서 기억해 두었다.
    let _ = app.emit(STATUS_EVENT, status);
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct HeardUtterance {
    id: u64,
    origin: AudioOrigin,
    text: String,
    /// ISO 639-1 코드. "en" 또는 "ko".
    language: &'static str,
    started_after_ms: u64,
}

impl From<Utterance> for HeardUtterance {
    fn from(utterance: Utterance) -> Self {
        Self {
            id: utterance.id,
            origin: utterance.origin,
            language: utterance.language.code(),
            text: utterance.text,
            started_after_ms: utterance.started_after.as_millis() as u64,
        }
    }
}

/// 문장이 끝나서, 앞서 보낸 절들을 한 문장으로 바꾸라는 알림.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MergedUtterances {
    replaced_ids: Vec<u64>,
    sentence: HeardUtterance,
}

/// 말하는 중이라 아직 바뀔 수 있는 글. 빈 글이면 그런 글이 지금은 없다는 뜻이다.
#[derive(Clone, Serialize)]
struct InterimText {
    origin: AudioOrigin,
    text: String,
}

#[derive(Clone, Serialize)]
struct TranscriptionFailure {
    origin: AudioOrigin,
    message: String,
}

/// 받아쓰기가 소리를 따라가고 있는지.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptionPace {
    /// 받아쓰기가 느려 자막이 늦어지고 있으면 `true`.
    is_behind: bool,
}

/// 발화 하나의 번역. 만들어지는 동안 여러 번 보내고, 마지막에 `is_final`을 켜서 보낸다.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Translation {
    utterance_id: u64,
    /// 지금까지 나온 번역 전체.
    text: String,
    is_final: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TranslationFailure {
    utterance_id: u64,
    message: String,
}

/// 통역에서 나온 이벤트를 화면에 보낸다.
fn show(app: &AppHandle, event: InterpreterEvent) {
    // 받을 창이 없으면 보낼 곳이 없을 뿐이므로 실패는 무시한다.
    let _ = match event {
        InterpreterEvent::Transcription(TranscriptionEvent::Heard(utterance)) => {
            app.emit(UTTERANCE_EVENT, HeardUtterance::from(utterance))
        }
        InterpreterEvent::Transcription(TranscriptionEvent::Merged {
            replaced_ids,
            sentence,
        }) => app.emit(
            UTTERANCES_MERGED_EVENT,
            MergedUtterances {
                replaced_ids,
                sentence: HeardUtterance::from(sentence),
            },
        ),
        InterpreterEvent::Transcription(TranscriptionEvent::Interim { origin, text }) => {
            app.emit(INTERIM_EVENT, InterimText { origin, text })
        }
        InterpreterEvent::Transcription(TranscriptionEvent::Failed { origin, error }) => app.emit(
            TRANSCRIPTION_FAILED_EVENT,
            TranscriptionFailure {
                origin,
                message: error.to_string(),
            },
        ),
        InterpreterEvent::Transcription(TranscriptionEvent::FallingBehind) => app.emit(
            TRANSCRIPTION_PACE_EVENT,
            TranscriptionPace { is_behind: true },
        ),
        InterpreterEvent::Transcription(TranscriptionEvent::CaughtUp) => app.emit(
            TRANSCRIPTION_PACE_EVENT,
            TranscriptionPace { is_behind: false },
        ),
        InterpreterEvent::Translation(TranslationEvent::Progress {
            utterance_id,
            text_so_far,
        }) => app.emit(
            TRANSLATION_EVENT,
            Translation {
                utterance_id,
                text: text_so_far,
                is_final: false,
            },
        ),
        InterpreterEvent::Translation(TranslationEvent::Finished { utterance_id, text }) => app
            .emit(
                TRANSLATION_EVENT,
                Translation {
                    utterance_id,
                    text,
                    is_final: true,
                },
            ),
        InterpreterEvent::Translation(TranslationEvent::Failed {
            utterance_id,
            error,
        }) => app.emit(
            TRANSLATION_FAILED_EVENT,
            TranslationFailure {
                utterance_id,
                message: error.to_string(),
            },
        ),
    };
}

/// 잠금을 쥔 스레드가 패닉했더라도 안의 값 자체는 멀쩡하므로 그대로 쓴다.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn status_is_sent_to_the_frontend_in_the_shape_it_expects() {
        let downloading = ListeningStatus::DownloadingModel {
            downloaded_bytes: 10,
            total_bytes: Some(100),
        };

        assert_eq!(
            serde_json::to_value(downloading).unwrap(),
            json!({ "kind": "downloadingModel", "downloadedBytes": 10, "totalBytes": 100 })
        );
        assert_eq!(
            serde_json::to_value(ListeningStatus::Finishing).unwrap(),
            json!({ "kind": "finishing" })
        );
    }

    #[test]
    fn a_finished_meeting_is_sent_to_the_frontend_in_the_shape_it_expects() {
        let saved = FinishedMeeting::Saved {
            folder_path: PathBuf::from("/meetings/2026-12-17_1432_출시 일정 회의"),
            title: "출시 일정 회의".into(),
            summary: Some("# 출시 일정 회의".into()),
            summary_error: None,
        };

        assert_eq!(
            serde_json::to_value(saved).unwrap(),
            json!({
                "kind": "saved",
                "folderPath": "/meetings/2026-12-17_1432_출시 일정 회의",
                "title": "출시 일정 회의",
                "summary": "# 출시 일정 회의",
                "summaryError": null,
            })
        );
        assert_eq!(
            serde_json::to_value(FinishedMeeting::NothingSaid).unwrap(),
            json!({ "kind": "nothingSaid" })
        );
    }
}
