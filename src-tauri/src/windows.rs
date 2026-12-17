//! 창을 다루는 동작.
//!
//! 창 이름(label)은 `tauri.conf.json`과 프런트엔드의 `App.tsx`가 함께 쓰므로
//! 여기 상수로 모아 둔다.

use tauri::{AppHandle, Manager, WindowEvent};

pub const OVERLAY_WINDOW: &str = "overlay";
pub const SETTINGS_WINDOW: &str = "settings";
pub const SUMMARY_WINDOW: &str = "summary";

/// 창을 보여주고 앞으로 가져온다.
pub fn show(app: &AppHandle, window_label: &str) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(window_label) {
        window.show()?;
        window.set_focus()?;
    }
    Ok(())
}

/// 창을 보여주되 앞으로 가져오지는 않는다.
/// 자막 창처럼, 사용자가 쓰고 있는 다른 앱(회의, 영상)의 입력을 가로채면 안 되는 창에 쓴다.
pub fn show_without_focus(app: &AppHandle, window_label: &str) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(window_label) {
        window.show()?;
    }
    Ok(())
}

pub fn hide(app: &AppHandle, window_label: &str) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(window_label) {
        window.hide()?;
    }
    Ok(())
}

/// 창의 닫기 버튼이 창을 없애지 않고 숨기기만 하게 한다.
/// 그래야 나중에 다시 보여줄 수 있다.
///
/// 숨길 때마다 `on_hidden`을 부른다. 보이지 않는 창이 하던 일을 정리하는 데 쓴다.
pub fn hide_instead_of_closing(
    app: &AppHandle,
    window_label: &str,
    on_hidden: impl Fn(&AppHandle) + Send + 'static,
) {
    let Some(window) = app.get_webview_window(window_label) else {
        return;
    };
    let window_to_hide = window.clone();
    let app = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            // 숨기기에 실패하면 창이 그대로 보일 뿐이므로 따로 처리하지 않는다.
            let _ = window_to_hide.hide();
            on_hidden(&app);
        }
    });
}
