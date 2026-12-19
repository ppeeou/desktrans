//! 음성 인식 모델을 준비하고 관리하는 일을 앱에 연결한다.
//!
//! 설정 창은 여기서 모델마다 "받아 두었는지, 얼마나 큰지, 지금 쓰이는지"를 알아내고,
//! 미리 받기·지우기·파일에서 가져오기를 시킨다. 번역을 켤 때의 모델 준비도 여기를 거친다.
//!
//! 파일을 다루는 일 자체는 `adapters::whisper_model`에 있다. 여기서는 "한 번에 하나만",
//! "쓰는 중인 모델은 지우지 않기" 같은 규칙을 지키고, 달라진 것을 화면에 알린다.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use desktrans_core::settings::WhisperModel;
use desktrans_core::whisper_files;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::adapters::whisper_model::{self, DownloadProgress, ModelFolder};
use crate::app_state::AppState;

/// 모델 파일이나 쓰이는 모델이 달라졌을 때 보내는 이벤트 이름. 프런트엔드의 `lib/ipc.ts`와 맞춘다.
const MODELS_CHANGED_EVENT: &str = "whisper-models-changed";

/// 모델을 내려받는 동안 진행 상황을 알리는 이벤트 이름.
const DOWNLOAD_PROGRESS_EVENT: &str = "whisper-model-download";

const BUSY_MESSAGE: &str = "모델을 내려받거나 가져오는 중입니다. 끝난 뒤에 다시 시도해 주세요.";

/// 모델 하나의 상태. 설정 창에 그대로 보여준다.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFile {
    model: WhisperModel,
    /// 내려받을 파일의 크기.
    download_bytes: u64,
    /// 이 PC에 있는 파일의 크기. 아직 없으면 없다.
    installed_bytes: Option<u64>,
}

/// 모든 모델의 상태.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    models: Vec<ModelFile>,
    /// 지금 번역에 쓰이고 있는 모델. 번역이 꺼져 있으면 없다.
    /// 설정에서 고른 모델과 다를 수 있다. 고른 모델은 번역을 껐다 켠 뒤부터 쓰인다.
    in_use: Option<WhisperModel>,
    /// 지금 내려받고 있는 모델. 진행률은 따로 이벤트로 알린다.
    downloading: Option<WhisperModel>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadReport {
    model: WhisperModel,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
}

pub struct WhisperModels {
    folder: ModelFolder,
    /// 모델 파일을 바꾸는 일(받기·가져오기·지우기)은 한 번에 하나만 한다.
    /// 같은 모델을 설정 창과 번역 켜기에서 동시에 받으면 임시 파일이 뒤섞인다.
    changing: tauri::async_runtime::Mutex<()>,
    in_use: Mutex<Option<WhisperModel>>,
    downloading: Mutex<Option<WhisperModel>>,
}

impl WhisperModels {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder: ModelFolder::new(folder),
            changing: tauri::async_runtime::Mutex::new(()),
            in_use: Mutex::new(None),
            downloading: Mutex::new(None),
        }
    }

    pub fn folder(&self) -> &Path {
        self.folder.path()
    }

    pub fn library(&self) -> Library {
        let models = WhisperModel::ALL
            .into_iter()
            .map(|model| ModelFile {
                model,
                download_bytes: model.download_bytes(),
                installed_bytes: self.folder.installed_bytes(model),
            })
            .collect();
        Library {
            models,
            in_use: *lock(&self.in_use),
            downloading: *lock(&self.downloading),
        }
    }

    pub fn is_installed(&self, model: WhisperModel) -> bool {
        self.folder.installed_bytes(model).is_some()
    }

    /// 모델 파일이 준비되면 그 경로를 돌려준다. 아직 없으면 `download_base_url`에서 받는다
    /// (비어 있으면 기본 배포처). 다른 모델을 받는 중이면 그것이 끝나기를 기다린다.
    pub async fn ensure_downloaded(
        &self,
        model: WhisperModel,
        download_base_url: &str,
        on_progress: impl FnMut(DownloadProgress),
    ) -> Result<PathBuf, String> {
        let _one_at_a_time = self.changing.lock().await;
        let file = self.folder.file_of(model);
        if !self.is_installed(model) {
            let url = whisper_files::download_url(download_base_url, model);
            *lock(&self.downloading) = Some(model);
            let downloaded = whisper_model::download(&url, &file, on_progress).await;
            *lock(&self.downloading) = None;
            downloaded.map_err(|error| {
                format!(
                    "{error} 설정에서 모델을 내려받는 주소를 바꾸거나, 따로 받은 파일을 가져올 수 있습니다."
                )
            })?;
        }
        Ok(file)
    }

    /// 사용자가 따로 구한 파일을 `model`로 쓸 수 있게 가져온다.
    /// 큰 파일을 복사하므로 오래 걸릴 수 있다.
    pub fn import(&self, model: WhisperModel, chosen: &Path) -> Result<(), String> {
        let _one_at_a_time = self.changing.try_lock().map_err(|_| BUSY_MESSAGE)?;
        self.folder
            .import(model, chosen)
            .map_err(|error| error.to_string())
    }

    pub fn delete(&self, model: WhisperModel) -> Result<(), String> {
        let _one_at_a_time = self.changing.try_lock().map_err(|_| BUSY_MESSAGE)?;
        if *lock(&self.in_use) == Some(model) {
            return Err(
                "지금 번역에 쓰고 있는 모델은 지울 수 없습니다. 번역을 끈 뒤에 지워 주세요."
                    .to_string(),
            );
        }
        self.folder.delete(model).map_err(|error| error.to_string())
    }

    /// 번역이 이 모델을 쓰기 시작했음을 기억한다.
    pub fn started_using(&self, model: WhisperModel) {
        *lock(&self.in_use) = Some(model);
    }

    /// 번역이 끝나 더는 어떤 모델도 쓰지 않음을 기억한다.
    pub fn stopped_using(&self) {
        *lock(&self.in_use) = None;
    }
}

/// 잠금을 쥔 스레드가 패닉했더라도 안의 값 자체는 멀쩡하므로 그대로 쓴다.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 모델 파일을 두는 곳: 앱 데이터 폴더 아래의 `models`.
pub fn folder_in(app: &AppHandle) -> tauri::Result<PathBuf> {
    Ok(app.path().app_data_dir()?.join("models"))
}

/// 모델 파일을 준비하고 그 경로를 돌려준다. 내려받는 동안의 진행 상황은 `on_progress`와
/// 설정 창 양쪽에 알린다.
pub async fn prepare(
    app: &AppHandle,
    model: WhisperModel,
    mut on_progress: impl FnMut(DownloadProgress),
) -> Result<PathBuf, String> {
    let download_base_url = app.state::<AppState>().settings().whisper_download_url;
    let result = app
        .state::<WhisperModels>()
        .ensure_downloaded(model, &download_base_url, |progress| {
            // 받을 창이 없으면 보낼 곳이 없을 뿐이다.
            let _ = app.emit(
                DOWNLOAD_PROGRESS_EVENT,
                DownloadReport {
                    model,
                    downloaded_bytes: progress.downloaded_bytes,
                    total_bytes: progress.total_bytes,
                },
            );
            on_progress(progress);
        })
        .await;
    // 실패했더라도 알린다. 설정 창이 "받는 중" 표시를 거둘 수 있게 한다.
    announce_change(app);
    result
}

/// 모델 파일이나 쓰이는 모델이 달라졌음을 모든 창에 알린다. 창은 상태를 다시 물어본다.
pub fn announce_change(app: &AppHandle) {
    // 받을 창이 없으면 보낼 곳이 없을 뿐이다.
    let _ = app.emit(MODELS_CHANGED_EVENT, ());
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    const MODEL_CONTENTS: &[u8] = b"lmgg-model-contents";

    /// 아무도 듣고 있지 않은 이 PC의 주소. 여기로 요청을 보내면 연결에 실패한다.
    fn address_nobody_listens_on() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    }

    /// 빈 모델 폴더와, 가져올 수 있는 모델 파일 하나.
    fn empty_models() -> (tempfile::TempDir, WhisperModels, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let file_to_import = folder.path().join("downloaded-elsewhere.bin");
        fs::write(&file_to_import, MODEL_CONTENTS).unwrap();
        let models = WhisperModels::new(folder.path().join("models"));
        (folder, models, file_to_import)
    }

    fn installed_bytes(models: &WhisperModels, model: WhisperModel) -> Option<u64> {
        models
            .library()
            .models
            .into_iter()
            .find(|file| file.model == model)
            .unwrap()
            .installed_bytes
    }

    #[test]
    fn the_library_lists_every_model_with_its_size_and_whether_it_is_installed() {
        let (_folder, models, file_to_import) = empty_models();
        models.import(WhisperModel::Small, &file_to_import).unwrap();

        let library = models.library();

        assert_eq!(
            serde_json::to_value(library).unwrap(),
            json!({
                "models": [
                    { "model": "base", "downloadBytes": 147_951_465, "installedBytes": null },
                    {
                        "model": "small",
                        "downloadBytes": 487_601_967,
                        "installedBytes": MODEL_CONTENTS.len(),
                    },
                    {
                        "model": "large-v3-turbo",
                        "downloadBytes": 574_041_195,
                        "installedBytes": null,
                    },
                ],
                "inUse": null,
                "downloading": null,
            })
        );
    }

    #[tokio::test]
    async fn a_missing_model_is_downloaded_from_the_given_address() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/whisper/ggml-base.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(MODEL_CONTENTS))
            .mount(&server)
            .await;
        let (_folder, models, _) = empty_models();
        let mirror = format!("{}/whisper", server.uri());

        let file = models
            .ensure_downloaded(WhisperModel::Base, &mirror, |_| {})
            .await
            .unwrap();

        assert_eq!(fs::read(file).unwrap(), MODEL_CONTENTS);
    }

    #[tokio::test]
    async fn an_installed_model_is_not_downloaded_again() {
        let (_folder, models, file_to_import) = empty_models();
        models.import(WhisperModel::Base, &file_to_import).unwrap();
        let nowhere = address_nobody_listens_on();

        let file = models
            .ensure_downloaded(WhisperModel::Base, &nowhere, |_| {})
            .await
            .unwrap();

        assert_eq!(fs::read(file).unwrap(), MODEL_CONTENTS);
    }

    #[tokio::test]
    async fn a_failed_download_says_what_else_can_be_done() {
        let (_folder, models, _) = empty_models();

        let error = models
            .ensure_downloaded(WhisperModel::Base, &address_nobody_listens_on(), |_| {})
            .await
            .unwrap_err();

        assert_eq!(models.library().downloading, None);

        assert!(error.contains("모델을 내려받을 수 없습니다"), "{error}");
        assert!(
            error.contains("따로 받은 파일을 가져올 수 있습니다"),
            "{error}"
        );
    }

    #[test]
    fn a_model_can_be_deleted_unless_it_is_in_use() {
        let (_folder, models, file_to_import) = empty_models();
        models.import(WhisperModel::Base, &file_to_import).unwrap();

        models.started_using(WhisperModel::Base);
        let refused = models.delete(WhisperModel::Base).unwrap_err();
        assert!(refused.contains("번역을 끈 뒤에"), "{refused}");
        assert_eq!(models.library().in_use, Some(WhisperModel::Base));
        assert!(installed_bytes(&models, WhisperModel::Base).is_some());

        models.stopped_using();
        models.delete(WhisperModel::Base).unwrap();
        assert_eq!(installed_bytes(&models, WhisperModel::Base), None);
    }

    #[tokio::test]
    async fn files_are_not_deleted_or_imported_while_another_change_is_under_way() {
        let (_folder, models, file_to_import) = empty_models();
        let download_in_progress = models.changing.lock().await;

        assert_eq!(models.delete(WhisperModel::Base), Err(BUSY_MESSAGE.into()));
        assert_eq!(
            models.import(WhisperModel::Base, &file_to_import),
            Err(BUSY_MESSAGE.into())
        );

        drop(download_in_progress);
        assert_eq!(models.import(WhisperModel::Base, &file_to_import), Ok(()));
    }
}
