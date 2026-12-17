//! 시스템 트레이(메뉴 막대) 아이콘과 메뉴.
//!
//! 자막 창에는 버튼을 거의 두지 않으므로, 설정 열기·종료 같은 동작은 여기서 한다.
//! 자막 창이 다른 창에 가려졌을 때를 위해 번역 켜기/끄기도 여기에 둔다.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, AppHandle};

use crate::updater::{self, Reason};
use crate::{commands, listening, windows};

const TOGGLE_LISTENING: &str = "toggle-listening";
const OPEN_OUTPUT_FOLDER: &str = "open-output-folder";
const OPEN_SETTINGS: &str = "open-settings";
const CHECK_FOR_UPDATES: &str = "check-for-updates";
const QUIT: &str = "quit";

pub fn create(app: &App) -> tauri::Result<()> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, TOGGLE_LISTENING, "번역 켜기/끄기", true, None::<&str>)?,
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

    let mut tray = TrayIconBuilder::new()
        .tooltip("desktrans")
        .menu(&menu)
        .on_menu_event(|app, event| handle_menu_click(app, event.id.as_ref()));
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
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
