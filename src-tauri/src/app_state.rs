//! 앱이 실행되는 동안 유지하는 상태.
//!
//! Tauri 명령 핸들러는 얇게 유지하고, 실제 동작은 여기 메서드에 둔다.
//! 이 타입은 Tauri에 의존하지 않으므로 임시 폴더만으로 테스트할 수 있다.

use std::sync::{Mutex, MutexGuard};

use desktrans_core::audio::AudioOrigin;
use desktrans_core::audio::level_monitor::LevelMonitor;
use desktrans_core::ports::{AudioError, AudioSource};
use desktrans_core::settings::{Settings, SettingsError};
use thiserror::Error;

use crate::settings_store::{SettingsStore, SettingsStoreError};

#[derive(Debug, Error)]
pub enum AppError {
    #[error(transparent)]
    InvalidSettings(#[from] SettingsError),
    #[error(transparent)]
    SettingsStore(#[from] SettingsStoreError),
    #[error(transparent)]
    Audio(#[from] AudioError),
}

pub struct AppState {
    settings: Mutex<Settings>,
    store: SettingsStore,
    /// 설정 창의 "입력 확인"이 켜져 있는 동안에만 값이 있다.
    input_check: Mutex<Option<LevelMonitor>>,
}

impl AppState {
    /// 저장된 설정으로 시작한다. 설정 파일을 읽지 못하면 기본값으로 시작하고,
    /// 무슨 일이 있었는지 호출자가 알 수 있게 오류를 함께 돌려준다.
    pub fn start(store: SettingsStore) -> (Self, Option<SettingsStoreError>) {
        let (settings, load_error) = match store.load() {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some(error)),
        };
        let state = Self {
            settings: Mutex::new(settings),
            store,
            input_check: Mutex::new(None),
        };
        (state, load_error)
    }

    pub fn settings(&self) -> Settings {
        self.lock_settings().clone()
    }

    /// 설정을 검증하고, 디스크에 저장한 뒤, 현재 설정을 교체한다.
    /// 검증이나 저장이 실패하면 현재 설정은 바뀌지 않는다.
    pub fn update_settings(&self, new_settings: Settings) -> Result<(), AppError> {
        new_settings.validate()?;
        self.store.save(&new_settings)?;
        *self.lock_settings() = new_settings;
        Ok(())
    }

    /// 입력 확인을 시작한다. 각 소스의 소리 크기가 `on_level(어느 소스, 0~1)`로 계속 전달된다.
    /// 이미 진행 중이었다면 그것을 멈추고 새로 시작한다.
    pub fn start_input_check(
        &self,
        sources: Vec<(AudioOrigin, Box<dyn AudioSource>)>,
        on_level: impl Fn(AudioOrigin, f32) + Send + Sync + 'static,
    ) -> Result<(), AppError> {
        let mut input_check = lock(&self.input_check);
        // 같은 장치를 두 번 열지 않도록 이전 캡처를 먼저 닫는다.
        *input_check = None;
        *input_check = Some(LevelMonitor::start(sources, on_level)?);
        Ok(())
    }

    pub fn stop_input_check(&self) {
        *lock(&self.input_check) = None;
    }

    #[cfg(test)]
    fn is_checking_input(&self) -> bool {
        lock(&self.input_check).is_some()
    }

    fn lock_settings(&self) -> MutexGuard<'_, Settings> {
        lock(&self.settings)
    }
}

/// 잠금을 쥔 스레드가 패닉했더라도 안의 값 자체는 멀쩡하므로 그대로 쓴다.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Arc;

    use desktrans_core::audio::{AudioChunk, AudioFormat};
    use desktrans_core::testing::FakeAudioSource;

    fn one_loud_tenth_of_a_second() -> Box<dyn AudioSource> {
        Box::new(FakeAudioSource::playing(vec![AudioChunk {
            format: AudioFormat {
                sample_rate: 16_000,
                channels: 1,
            },
            samples: vec![1.0; 1_600],
        }]))
    }

    fn state_in(folder: &tempfile::TempDir) -> AppState {
        let store = SettingsStore::new(folder.path().join("settings.json"));
        AppState::start(store).0
    }

    #[test]
    fn updated_settings_are_kept_and_survive_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let mut new_settings = Settings::default();
        new_settings.overlay.font_size_px = 40;

        state_in(&folder)
            .update_settings(new_settings.clone())
            .unwrap();

        assert_eq!(state_in(&folder).settings(), new_settings);
    }

    #[test]
    fn invalid_settings_are_rejected_and_change_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let state = state_in(&folder);
        let mut invalid = Settings::default();
        invalid.audio.capture_system_audio = false;
        invalid.audio.capture_microphone = false;

        let result = state.update_settings(invalid);

        assert!(matches!(result, Err(AppError::InvalidSettings(_))));
        assert_eq!(state.settings(), Settings::default());
        assert!(!folder.path().join("settings.json").exists());
    }

    #[test]
    fn a_broken_settings_file_falls_back_to_defaults_and_reports_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, "{ not json").unwrap();

        let (state, load_error) = AppState::start(SettingsStore::new(path));

        assert_eq!(state.settings(), Settings::default());
        assert!(load_error.is_some());
    }

    #[test]
    fn input_check_reports_levels_until_it_is_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let state = state_in(&folder);
        let levels = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&levels);

        state
            .start_input_check(
                vec![(AudioOrigin::Microphone, one_loud_tenth_of_a_second())],
                move |origin, level| sink.lock().unwrap().push((origin, level)),
            )
            .unwrap();

        assert_eq!(*levels.lock().unwrap(), [(AudioOrigin::Microphone, 1.0)]);
        assert!(state.is_checking_input());

        state.stop_input_check();
        assert!(!state.is_checking_input());
    }

    #[test]
    fn input_check_that_cannot_start_reports_why_and_stays_off() {
        let folder = tempfile::tempdir().unwrap();
        let state = state_in(&folder);
        let no_microphone: Box<dyn AudioSource> = Box::new(FakeAudioSource::failing(
            AudioError::DeviceNotFound("마이크".into()),
        ));

        let result =
            state.start_input_check(vec![(AudioOrigin::Microphone, no_microphone)], |_, _| {});

        assert!(matches!(result, Err(AppError::Audio(_))));
        assert!(!state.is_checking_input());
    }
}
