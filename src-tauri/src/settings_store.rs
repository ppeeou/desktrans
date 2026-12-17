//! 설정을 JSON 파일로 저장하고 불러오는 어댑터.
//!
//! 설정의 모양과 규칙은 `desktrans_core::settings`에 있고, 여기서는 디스크 입출력만 한다.
//! 파일 경로를 밖에서 받기 때문에 테스트에서는 임시 폴더를 쓸 수 있다.

use std::fs;
use std::io;
use std::path::PathBuf;

use desktrans_core::settings::Settings;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SettingsStoreError {
    #[error("설정 파일을 읽거나 쓸 수 없습니다: {0}")]
    Io(#[from] io::Error),
    #[error("설정 파일의 형식이 올바르지 않습니다: {0}")]
    Format(#[from] serde_json::Error),
}

pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// 저장된 설정을 읽는다. 파일이 아직 없으면(첫 실행) 기본값을 돌려준다.
    pub fn load(&self) -> Result<Settings, SettingsStoreError> {
        match fs::read_to_string(&self.path) {
            Ok(json) => Ok(serde_json::from_str(&json)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(error) => Err(error.into()),
        }
    }

    /// 설정을 저장한다.
    ///
    /// 임시 파일에 먼저 쓰고 이름을 바꾸므로, 쓰는 도중 앱이 죽어도 기존 파일이 깨지지 않는다.
    pub fn save(&self, settings: &Settings) -> Result<(), SettingsStoreError> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary_path = self.path.with_extension("json.tmp");
        fs::write(&temporary_path, serde_json::to_string_pretty(settings)?)?;
        fs::rename(&temporary_path, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use desktrans_core::settings::WhisperModel;

    fn store_in(folder: &tempfile::TempDir) -> SettingsStore {
        SettingsStore::new(folder.path().join("nested").join("settings.json"))
    }

    #[test]
    fn first_run_without_a_file_gives_defaults() {
        let folder = tempfile::tempdir().unwrap();

        let settings = store_in(&folder).load().unwrap();

        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn saved_settings_can_be_loaded_again() {
        let folder = tempfile::tempdir().unwrap();
        let store = store_in(&folder);
        let settings = Settings {
            whisper_model: WhisperModel::Base,
            ..Settings::default()
        };

        store.save(&settings).unwrap();

        assert_eq!(store.load().unwrap(), settings);
    }

    #[test]
    fn saving_leaves_no_temporary_file_behind() {
        let folder = tempfile::tempdir().unwrap();
        let store = store_in(&folder);

        store.save(&Settings::default()).unwrap();

        let files: Vec<_> = fs::read_dir(folder.path().join("nested"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(files, ["settings.json"]);
    }

    #[test]
    fn a_broken_file_is_reported_instead_of_silently_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, "{ not json").unwrap();

        let result = SettingsStore::new(path).load();

        assert!(matches!(result, Err(SettingsStoreError::Format(_))));
    }
}
