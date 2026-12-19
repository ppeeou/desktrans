//! desktrans 앱의 껍데기.
//!
//! 순수 로직은 `desktrans-core`에 있고, 이 크레이트는 그것을 실제 세계
//! (창, 트레이, 파일, 오디오 장치, Whisper, 언어 모델)에 연결한다.

mod adapters;
mod app_state;
mod commands;
#[cfg(test)]
mod end_to_end_tests;
mod launch_options;
mod listening;
mod listening_switch;
mod recording_badge;
mod settings_store;
mod tray;
mod updater;
mod whisper_models;
mod windows;

use tauri::Manager;

use app_state::AppState;
use launch_options::LaunchOptions;
use listening::{MeetingSwitch, Remembered};
use settings_store::SettingsStore;
use whisper_models::WhisperModels;

const SETTINGS_FILE_NAME: &str = "settings.json";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let settings_path = app.path().app_config_dir()?.join(SETTINGS_FILE_NAME);
            let (state, load_error) = AppState::start(SettingsStore::new(settings_path));
            if let Some(error) = load_error {
                eprintln!("기본 설정으로 시작합니다. {error}");
            }
            app.manage(state);
            let launch_options = LaunchOptions::from_args(std::env::args());
            let listen_on_launch = launch_options.listen_on_launch;
            let stop_after = launch_options.stop_after;
            let show_settings_on_launch = launch_options.show_settings_on_launch;
            app.manage(launch_options);
            app.manage(MeetingSwitch::default());
            app.manage(Remembered::default());
            app.manage(WhisperModels::new(whisper_models::folder_in(app.handle())?));

            tray::create(app)?;
            windows::hide_instead_of_closing(
                app.handle(),
                windows::SETTINGS_WINDOW,
                commands::stop_input_check_because_settings_closed,
            );
            windows::hide_instead_of_closing(app.handle(), windows::SUMMARY_WINDOW, |_| {});
            updater::check_in_background(app.handle(), updater::Reason::AppLaunched);
            if listen_on_launch {
                listening::listen_on_launch(app.handle(), stop_after);
            }
            if show_settings_on_launch {
                windows::show(app.handle(), windows::SETTINGS_WINDOW)?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::start_input_check,
            commands::stop_input_check,
            commands::start_listening,
            commands::stop_listening,
            commands::get_listening_status,
            commands::get_last_meeting,
            commands::open_last_meeting_folder,
            commands::list_models,
            commands::has_claude_api_key,
            commands::set_claude_api_key,
            commands::list_whisper_models,
            commands::download_whisper_model,
            commands::delete_whisper_model,
            commands::import_whisper_model,
            commands::open_whisper_model_folder,
        ])
        .run(tauri::generate_context!())
        // 앱을 시작조차 못 한 경우이므로 원인을 보여주고 끝내는 것 말고는 할 일이 없다.
        .expect("Desktrans를 시작할 수 없습니다");
}
