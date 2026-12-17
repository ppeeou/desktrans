//! 새 버전 확인과 설치.
//!
//! 새 버전은 GitHub Releases에 올라온다. 주소와 서명 확인용 공개키는
//! `tauri.conf.json`의 `plugins.updater`에 있다.
//!
//! 순서: 새 버전이 있는지 확인 → 사용자에게 물어보기 → 내려받아 설치 → 앱 다시 시작.
//! 내려받은 파일은 서명이 맞아야만 설치되므로, 다른 사람이 만든 파일로 바꿔치기할 수 없다.

use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_updater::UpdaterExt;

use crate::listening::MeetingSwitch;

const DIALOG_TITLE: &str = "Desktrans 업데이트";

/// 무엇 때문에 업데이트를 확인하는지. 결과를 얼마나 알릴지가 달라진다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// 앱을 켤 때 자동으로. 새 버전이 있을 때만 묻고, 없거나 확인에 실패하면 조용히 넘어간다.
    AppLaunched,
    /// 사용자가 트레이 메뉴에서 직접. 결과를 항상 알려준다.
    UserAsked,
}

/// 업데이트 확인을 시작하고 곧바로 돌아온다. 이후 과정은 뒤에서 진행된다.
pub fn check_in_background(app: &AppHandle, reason: Reason) {
    // 개발 중인 빌드는 배포된 적이 없으므로, 켤 때마다 확인해 봐야 실패할 뿐이다.
    if reason == Reason::AppLaunched && cfg!(debug_assertions) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move { check(app, reason).await });
}

async fn check(app: AppHandle, reason: Reason) {
    let update = match find_update(&app).await {
        Ok(Some(update)) => update,
        Ok(None) => {
            if reason == Reason::UserAsked {
                let version = app.package_info().version.to_string();
                tell(&app, MessageDialogKind::Info, up_to_date_message(&version)).await;
            }
            return;
        }
        Err(error) => {
            let message = format!("업데이트를 확인할 수 없습니다.\n\n{error}");
            match reason {
                Reason::UserAsked => tell(&app, MessageDialogKind::Error, message).await,
                Reason::AppLaunched => eprintln!("{message}"),
            }
            return;
        }
    };

    let prompt = update_prompt(
        &update.current_version,
        &update.version,
        update.body.as_deref(),
    );
    if !ask_to_update(&app, prompt).await {
        return;
    }
    // 설치하면 앱이 다시 시작되므로, 진행 중인 회의가 있으면 요약 없이 끊긴다.
    if !app.state::<MeetingSwitch>().is_off() {
        let message = "번역이 켜져 있습니다. 번역을 끈 뒤 다시 업데이트해 주세요.".to_string();
        tell(&app, MessageDialogKind::Warning, message).await;
        return;
    }

    match update.download_and_install(|_, _| {}, || {}).await {
        Ok(()) => app.restart(),
        Err(error) => {
            let message = format!("업데이트를 설치할 수 없습니다.\n\n{error}");
            tell(&app, MessageDialogKind::Error, message).await;
        }
    }
}

async fn find_update(
    app: &AppHandle,
) -> tauri_plugin_updater::Result<Option<tauri_plugin_updater::Update>> {
    app.updater()?.check().await
}

fn up_to_date_message(version: &str) -> String {
    format!("최신 버전을 쓰고 있습니다. (버전 {version})")
}

/// 새 버전을 설치할지 묻는 글. 릴리스 노트가 있으면 함께 보여준다.
fn update_prompt(current_version: &str, new_version: &str, release_notes: Option<&str>) -> String {
    let mut prompt = format!(
        "새 버전 {new_version}이 있습니다. (지금 버전 {current_version})\n\
         지금 업데이트할까요? 설치가 끝나면 앱이 다시 시작됩니다."
    );
    if let Some(notes) = release_notes
        .map(str::trim)
        .filter(|notes| !notes.is_empty())
    {
        prompt.push_str(&format!("\n\n바뀐 점:\n{notes}"));
    }
    prompt
}

/// 업데이트할지 묻는 창을 띄우고 답을 기다린다.
async fn ask_to_update(app: &AppHandle, prompt: String) -> bool {
    let buttons = MessageDialogButtons::OkCancelCustom("업데이트".into(), "나중에".into());
    show_dialog(app, MessageDialogKind::Info, prompt, buttons).await
}

/// 알림 창을 띄우고 사용자가 닫을 때까지 기다린다.
async fn tell(app: &AppHandle, kind: MessageDialogKind, message: String) {
    show_dialog(app, kind, message, MessageDialogButtons::Ok).await;
}

async fn show_dialog(
    app: &AppHandle,
    kind: MessageDialogKind,
    message: String,
    buttons: MessageDialogButtons,
) -> bool {
    let app = app.clone();
    // 창이 닫히기를 기다리는 동안 다른 일이 멈추지 않도록 별도 스레드에서 기다린다.
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .message(message)
            .title(DIALOG_TITLE)
            .kind(kind)
            .buttons(buttons)
            .blocking_show()
    })
    .await
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_names_both_versions() {
        let prompt = update_prompt("0.1.0", "0.2.0", None);

        assert!(prompt.contains("새 버전 0.2.0"));
        assert!(prompt.contains("지금 버전 0.1.0"));
        assert!(!prompt.contains("바뀐 점"));
    }

    #[test]
    fn the_prompt_includes_release_notes_when_there_are_any() {
        let prompt = update_prompt("0.1.0", "0.2.0", Some("  - 자막 지연 개선\n"));

        assert!(prompt.ends_with("바뀐 점:\n- 자막 지연 개선"));
    }

    #[test]
    fn blank_release_notes_are_left_out() {
        assert!(!update_prompt("0.1.0", "0.2.0", Some("  \n")).contains("바뀐 점"));
    }
}
