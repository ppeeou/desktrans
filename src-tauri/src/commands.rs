//! 프런트엔드가 호출하는 Tauri 명령.
//!
//! 여기에는 로직을 두지 않는다. `AppState`의 메서드를 호출하고, 결과를 화면에
//! 전달하기 좋은 형태(오류는 한국어 문자열)로 바꾸는 일만 한다.

use std::path::{Path, PathBuf};

use desktrans_core::audio::AudioOrigin;
use desktrans_core::llm::claude;
use desktrans_core::settings::{LlmProvider, Settings, WhisperModel};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::adapters;
use crate::app_state::AppState;
use crate::launch_options::LaunchOptions;
use crate::listening::{self, FinishedMeeting, ListeningStatus, Remembered};
use crate::whisper_models::{self, Library, WhisperModels};

/// 설정이 바뀌면 모든 창에 보내는 이벤트 이름. 프런트엔드의 `lib/ipc.ts`와 맞춘다.
pub const SETTINGS_CHANGED_EVENT: &str = "settings-changed";

/// 입력 확인 중에 소스별 소리 크기를 알리는 이벤트 이름.
pub const AUDIO_LEVEL_EVENT: &str = "audio-level";

/// 사용자가 멈추지 않았는데 입력 확인이 끝났을 때(설정 창을 닫음) 알리는 이벤트 이름.
pub const INPUT_CHECK_STOPPED_EVENT: &str = "input-check-stopped";

#[derive(Clone, Serialize)]
struct AudioLevel {
    origin: AudioOrigin,
    /// 0.0(무음) ~ 1.0(최대).
    level: f32,
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings()
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<(), String> {
    state
        .update_settings(settings.clone())
        .map_err(|error| error.to_string())?;
    app.emit(SETTINGS_CHANGED_EVENT, settings)
        .map_err(|error| error.to_string())
}

/// 저장된 설정에서 켜 둔 소스들의 입력 확인을 시작한다.
#[tauri::command]
pub fn start_input_check(
    app: AppHandle,
    state: State<'_, AppState>,
    launch_options: State<'_, LaunchOptions>,
) -> Result<(), String> {
    let sources =
        adapters::audio_sources(&state.settings().audio, launch_options.input_wav.as_deref());
    state
        .start_input_check(sources, move |origin, level| {
            // 창이 닫히는 중이면 보낼 곳이 없을 수 있다. 레벨 하나쯤은 버려도 된다.
            let _ = app.emit(AUDIO_LEVEL_EVENT, AudioLevel { origin, level });
        })
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn stop_input_check(state: State<'_, AppState>) {
    state.stop_input_check();
}

/// 번역을 켠다. 모델을 내려받아야 하면 오래 걸릴 수 있고, 진행 상황은 이벤트로 전달된다.
#[tauri::command]
pub async fn start_listening(app: AppHandle) -> Result<(), String> {
    listening::turn_on(app).await
}

#[tauri::command]
pub async fn stop_listening(app: AppHandle) {
    listening::turn_off(app).await;
}

/// 창이 처음 열릴 때 현재 상태를 알기 위해 부른다. 이후 변화는 이벤트로 받는다.
#[tauri::command]
pub fn get_listening_status(remembered: State<'_, Remembered>) -> ListeningStatus {
    remembered.status()
}

/// 가장 최근에 끝난 회의의 결과. 요약 창이 열릴 때 부른다.
#[tauri::command]
pub fn get_last_meeting(remembered: State<'_, Remembered>) -> Option<FinishedMeeting> {
    remembered.last_meeting()
}

/// 가장 최근에 끝난 회의의 폴더를 파일 탐색기에서 연다.
#[tauri::command]
pub fn open_last_meeting_folder(
    app: AppHandle,
    remembered: State<'_, Remembered>,
) -> Result<(), String> {
    match remembered.last_meeting() {
        Some(FinishedMeeting::Saved { folder_path, .. }) => open_folder(&app, &folder_path),
        _ => Err("열 수 있는 회의 폴더가 없습니다.".to_string()),
    }
}

/// 회의 폴더들이 모여 있는 회의록 저장 폴더를 파일 탐색기에서 연다.
pub fn open_output_folder(app: &AppHandle) -> Result<(), String> {
    let root = listening::output_root(app, &app.state::<AppState>().settings())?;
    // 아직 회의를 한 번도 하지 않았다면 폴더가 없다. 빈 폴더라도 열어 위치를 알려준다.
    std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    open_folder(app, &root)
}

fn open_folder(app: &AppHandle, folder: &Path) -> Result<(), String> {
    app.opener()
        .open_path(folder.to_string_lossy(), None::<&str>)
        .map_err(|error| format!("폴더를 열 수 없습니다: {error}"))
}

/// 설정 화면에서 고를 수 있는 모델 이름들.
/// Claude는 정해진 목록이고, Ollama는 이 PC에 설치된 모델을 `ollama_url`에 물어본다.
#[tauri::command]
pub async fn list_models(provider: LlmProvider, ollama_url: String) -> Result<Vec<String>, String> {
    match provider {
        LlmProvider::Claude => Ok(claude::MODELS
            .iter()
            .map(|model| model.to_string())
            .collect()),
        // 응답을 기다리는 동안 화면이 멈추지 않도록 별도 스레드에서 물어본다.
        LlmProvider::Ollama => tauri::async_runtime::spawn_blocking(move || {
            adapters::llm_ollama::installed_models(&ollama_url)
        })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string()),
    }
}

/// Claude API 키가 저장되어 있는지. 키 자체는 화면으로 돌려보내지 않는다.
#[tauri::command]
pub fn has_claude_api_key() -> bool {
    adapters::keychain::claude_api_key().is_some()
}

/// Claude API 키를 운영체제의 보안 저장소에 저장한다. 빈 문자열이면 지운다.
#[tauri::command]
pub fn set_claude_api_key(key: String) -> Result<(), String> {
    adapters::keychain::store_claude_api_key(&key)
}

/// 음성 인식 모델마다 받아 두었는지, 얼마나 큰지와, 지금 번역에 쓰이는 모델.
#[tauri::command]
pub fn list_whisper_models(models: State<'_, WhisperModels>) -> Library {
    models.library()
}

/// 모델을 미리 내려받는다. 이미 있으면 아무것도 하지 않는다. 진행 상황은 이벤트로 전달된다.
#[tauri::command]
pub async fn download_whisper_model(app: AppHandle, model: WhisperModel) -> Result<(), String> {
    whisper_models::prepare(&app, model, |_| {})
        .await
        .map(|_| ())
}

#[tauri::command]
pub fn delete_whisper_model(
    app: AppHandle,
    models: State<'_, WhisperModels>,
    model: WhisperModel,
) -> Result<(), String> {
    let result = models.delete(model);
    whisper_models::announce_change(&app);
    result
}

/// 사용자가 따로 구한 모델 파일(`path`)을 `model`로 쓸 수 있게 가져온다.
#[tauri::command]
pub async fn import_whisper_model(
    app: AppHandle,
    model: WhisperModel,
    path: PathBuf,
) -> Result<(), String> {
    let app_for_copy = app.clone();
    // 수백 MB를 복사하는 동안 화면이 멈추지 않도록 별도 스레드에서 한다.
    let result = tauri::async_runtime::spawn_blocking(move || {
        app_for_copy.state::<WhisperModels>().import(model, &path)
    })
    .await
    .map_err(|error| error.to_string());
    whisper_models::announce_change(&app);
    result?
}

/// 모델 파일들이 있는 폴더를 파일 탐색기에서 연다.
#[tauri::command]
pub fn open_whisper_model_folder(
    app: AppHandle,
    models: State<'_, WhisperModels>,
) -> Result<(), String> {
    // 아직 받은 모델이 없으면 폴더도 없다. 빈 폴더라도 열어 위치를 알려준다.
    std::fs::create_dir_all(models.folder()).map_err(|error| error.to_string())?;
    open_folder(&app, models.folder())
}

/// 설정 창이 숨겨질 때 부른다. 보이지 않는 창이 마이크를 계속 쥐고 있지 않게 한다.
pub fn stop_input_check_because_settings_closed(app: &AppHandle) {
    app.state::<AppState>().stop_input_check();
    let _ = app.emit(INPUT_CHECK_STOPPED_EVENT, ());
}
