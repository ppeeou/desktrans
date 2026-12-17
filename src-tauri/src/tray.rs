//! 시스템 트레이(메뉴 막대) 아이콘과 메뉴.
//!
//! 앱을 켜면 화면에는 아무 창도 뜨지 않고 이 아이콘만 생긴다. 번역을 시작하고 끝내는 것,
//! 설정 열기, 종료가 모두 여기서 이뤄진다.
//!
//! 번역 상태에 따라 아이콘과 첫 메뉴 항목이 바뀐다. 녹음 중에는 아이콘에 빨간 점이 붙는다.

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, AppHandle, Manager, Wry};

use crate::listening::ListeningStatus;
use crate::recording_badge::with_recording_dot;
use crate::updater::{self, Reason};
use crate::{commands, listening, windows};

const TRAY_ID: &str = "desktrans";

const TOGGLE_LISTENING: &str = "toggle-listening";
const OPEN_OUTPUT_FOLDER: &str = "open-output-folder";
const OPEN_SETTINGS: &str = "open-settings";
const CHECK_FOR_UPDATES: &str = "check-for-updates";
const QUIT: &str = "quit";

/// 상태가 바뀔 때 고쳐야 하는 것들. 만들 때 받아 두었다가 `reflect`에서 쓴다.
struct TrayParts {
    toggle_item: MenuItem<Wry>,
    idle_icon: Option<Image<'static>>,
    recording_icon: Option<Image<'static>>,
}

pub fn create(app: &App) -> tauri::Result<()> {
    let toggle = toggle_item_for(&ListeningStatus::Off);
    let toggle_item = MenuItem::with_id(
        app,
        TOGGLE_LISTENING,
        toggle.text,
        toggle.enabled,
        None::<&str>,
    )?;
    let menu = Menu::with_items(
        app,
        &[
            &toggle_item,
            &MenuItem::with_id(
                app,
                OPEN_OUTPUT_FOLDER,
                "회의록 폴더 열기",
                true,
                None::<&str>,
            )?,
            &MenuItem::with_id(app, OPEN_SETTINGS, "설정", true, None::<&str>)?,
            &MenuItem::with_id(app, CHECK_FOR_UPDATES, "업데이트 확인", true, None::<&str>)?,
            &MenuItem::with_id(app, QUIT, "종료", true, None::<&str>)?,
        ],
    )?;

    let idle_icon = app
        .default_window_icon()
        .map(|icon| icon.clone().to_owned());
    let recording_icon = idle_icon.as_ref().map(|icon| {
        let pixels = with_recording_dot(icon.rgba(), icon.width(), icon.height());
        Image::new_owned(pixels, icon.width(), icon.height())
    });

    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(tooltip_for(&ListeningStatus::Off))
        .menu(&menu)
        .on_menu_event(|app, event| handle_menu_click(app, event.id.as_ref()));
    if let Some(icon) = &idle_icon {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;

    app.manage(TrayParts {
        toggle_item,
        idle_icon,
        recording_icon,
    });
    Ok(())
}

/// 번역 상태가 바뀔 때마다 불러, 아이콘과 메뉴를 그 상태에 맞춘다.
pub fn reflect(app: &AppHandle, status: &ListeningStatus) {
    let Some(parts) = app.try_state::<TrayParts>() else {
        return;
    };
    // 아래 호출들이 실패해도 번역에는 지장이 없다. 표시가 잠깐 어긋날 뿐이다.
    let toggle = toggle_item_for(status);
    let _ = parts.toggle_item.set_text(toggle.text);
    let _ = parts.toggle_item.set_enabled(toggle.enabled);

    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let icon = if is_recording(status) {
            &parts.recording_icon
        } else {
            &parts.idle_icon
        };
        let _ = tray.set_icon(icon.clone());
        let _ = tray.set_tooltip(Some(tooltip_for(status)));
    }
}

/// 메뉴 첫 항목의 모습. 누르면 번역을 시작하거나 끝낸다.
#[derive(Debug, PartialEq)]
struct ToggleItem {
    text: &'static str,
    enabled: bool,
}

fn toggle_item_for(status: &ListeningStatus) -> ToggleItem {
    let (text, enabled) = match status {
        ListeningStatus::Off => ("번역 시작 (자막 창 열기)", true),
        ListeningStatus::DownloadingModel { .. } | ListeningStatus::LoadingModel => {
            ("번역 준비 중… (누르면 취소)", true)
        }
        ListeningStatus::On => ("번역 끝내기", true),
        // 회의록을 정리하는 동안에는 시작도 끝내기도 할 수 없다.
        ListeningStatus::Finishing => ("회의록 정리 중…", false),
    };
    ToggleItem { text, enabled }
}

/// 지금 소리를 받아쓰고 있는지. 이때만 아이콘에 빨간 점을 붙인다.
fn is_recording(status: &ListeningStatus) -> bool {
    matches!(status, ListeningStatus::On)
}

fn tooltip_for(status: &ListeningStatus) -> &'static str {
    if is_recording(status) {
        "Desktrans — 번역 중"
    } else {
        "Desktrans"
    }
}

fn handle_menu_click(app: &AppHandle, menu_id: &str) {
    match menu_id {
        TOGGLE_LISTENING => listening::toggle(app),
        OPEN_OUTPUT_FOLDER => {
            if let Err(message) = commands::open_output_folder(app) {
                eprintln!("{message}");
            }
        }
        OPEN_SETTINGS => {
            if let Err(error) = windows::show(app, windows::SETTINGS_WINDOW) {
                eprintln!("설정 창을 열 수 없습니다: {error}");
            }
        }
        CHECK_FOR_UPDATES => updater::check_in_background(app, Reason::UserAsked),
        QUIT => app.exit(0),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREPARING: ListeningStatus = ListeningStatus::DownloadingModel {
        downloaded_bytes: 1,
        total_bytes: None,
    };

    #[test]
    fn when_off_the_first_item_starts_translation() {
        let item = toggle_item_for(&ListeningStatus::Off);

        assert_eq!(item.text, "번역 시작 (자막 창 열기)");
        assert!(item.enabled);
    }

    #[test]
    fn when_on_the_first_item_ends_translation() {
        assert_eq!(toggle_item_for(&ListeningStatus::On).text, "번역 끝내기");
    }

    #[test]
    fn while_getting_ready_the_first_item_cancels() {
        assert_eq!(
            toggle_item_for(&PREPARING).text,
            "번역 준비 중… (누르면 취소)"
        );
        assert_eq!(
            toggle_item_for(&ListeningStatus::LoadingModel),
            toggle_item_for(&PREPARING)
        );
    }

    #[test]
    fn while_finishing_the_first_item_cannot_be_pressed() {
        assert!(!toggle_item_for(&ListeningStatus::Finishing).enabled);
    }

    #[test]
    fn only_actual_listening_counts_as_recording() {
        assert!(is_recording(&ListeningStatus::On));
        for not_recording in [
            ListeningStatus::Off,
            PREPARING,
            ListeningStatus::LoadingModel,
            ListeningStatus::Finishing,
        ] {
            assert!(!is_recording(&not_recording), "{not_recording:?}");
        }
    }

    #[test]
    fn the_tooltip_says_when_translation_is_running() {
        assert_eq!(tooltip_for(&ListeningStatus::On), "Desktrans — 번역 중");
        assert_eq!(tooltip_for(&ListeningStatus::Off), "Desktrans");
    }
}
