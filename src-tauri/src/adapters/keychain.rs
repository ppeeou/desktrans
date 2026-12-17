//! Claude API 키를 운영체제의 보안 저장소(macOS 키체인, Windows 자격 증명 관리자)에 둔다.
//!
//! 키는 비밀번호와 같아서 설정 파일(평문 JSON)에 적지 않는다.

use keyring::Entry;

const SERVICE: &str = "com.desktrans.app";
const CLAUDE_API_KEY: &str = "claude-api-key";

/// 저장해 둔 Claude API 키. 저장한 적이 없거나 읽을 수 없으면 없다.
pub fn claude_api_key() -> Option<String> {
    let key = entry().ok()?.get_password().ok()?;
    (!key.is_empty()).then_some(key)
}

/// Claude API 키를 저장한다. 빈 문자열을 주면 저장해 둔 키를 지운다.
pub fn store_claude_api_key(key: &str) -> Result<(), String> {
    let entry = entry()?;
    let key = key.trim();
    let result = if key.is_empty() {
        match entry.delete_credential() {
            // 지울 키가 원래 없었다면 이미 원하는 상태다.
            Err(keyring::Error::NoEntry) => Ok(()),
            other => other,
        }
    } else {
        entry.set_password(key)
    };
    result.map_err(|error| format!("API 키를 저장할 수 없습니다: {error}"))
}

fn entry() -> Result<Entry, String> {
    Entry::new(SERVICE, CLAUDE_API_KEY)
        .map_err(|error| format!("보안 저장소를 열 수 없습니다: {error}"))
}
