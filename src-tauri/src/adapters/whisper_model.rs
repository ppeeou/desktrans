//! Whisper 모델 파일을 준비하고 관리하는 어댑터.
//!
//! 모델은 수백 MB라 앱에 넣어 배포하지 않고, 처음 필요할 때 내려받아 앱 데이터 폴더에 둔다.
//! 내려받을 수 없는 환경을 위해, 사용자가 따로 구한 파일을 가져올 수도 있다.
//!
//! 받거나 가져오는 동안에는 `.part`로 끝나는 임시 이름을 쓰고, 끝난 뒤에 진짜 이름으로 바꾼다.
//! 그래서 진짜 이름의 파일이 있으면 언제나 온전한 파일이다.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use desktrans_core::settings::WhisperModel;
use desktrans_core::whisper_files;
use thiserror::Error;

/// 진행 상황을 이 정도 받을 때마다 알린다. 너무 자주 알리면 화면 갱신만 바빠진다.
const REPORT_EVERY_BYTES: u64 = 1024 * 1024;

/// 연결이 이 시간 안에 되지 않으면 포기한다. 접속이 막힌 망에서 한없이 기다리지 않게 한다.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    /// 전체 크기. 서버가 알려주지 않으면 없다.
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Error)]
pub enum ModelFileError {
    #[error("모델을 내려받을 수 없습니다: {0}")]
    Network(#[from] reqwest::Error),
    #[error("모델 파일을 저장할 수 없습니다: {0}")]
    Io(#[from] io::Error),
    #[error("모델을 받다가 연결이 끊겼습니다. 다시 시도해 주세요.")]
    Incomplete,
    #[error(
        "받은 파일이 Whisper 모델이 아닙니다. 접속이 막혀 안내 페이지가 대신 내려왔을 수 있습니다."
    )]
    DownloadedSomethingElse,
    #[error("고른 파일이 Whisper 모델(ggml 형식의 .bin 파일)이 아닙니다.")]
    ChoseSomethingElse,
}

/// 모델 파일들을 두는 폴더.
pub struct ModelFolder {
    path: PathBuf,
}

impl ModelFolder {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 이 모델의 파일이 있어야 할 자리. 파일이 실제로 있는지는 알려주지 않는다.
    pub fn file_of(&self, model: WhisperModel) -> PathBuf {
        self.path.join(model.file_name())
    }

    /// 이 PC에 있는 모델 파일의 크기. 없으면 `None`.
    pub fn installed_bytes(&self, model: WhisperModel) -> Option<u64> {
        let file = fs::metadata(self.file_of(model)).ok()?;
        file.is_file().then_some(file.len())
    }

    /// 모델 파일을 지운다. 원래 없었다면 아무 일도 하지 않는다.
    pub fn delete(&self, model: WhisperModel) -> Result<(), ModelFileError> {
        match fs::remove_file(self.file_of(model)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// 사용자가 따로 구한 모델 파일(`chosen`)을 이 폴더로 복사해 `model`로 쓸 수 있게 한다.
    /// 원래 파일은 그대로 둔다.
    pub fn import(&self, model: WhisperModel, chosen: &Path) -> Result<(), ModelFileError> {
        if !starts_like_a_model(chosen)? {
            return Err(ModelFileError::ChoseSomethingElse);
        }
        let destination = self.file_of(model);
        fs::create_dir_all(&self.path)?;
        let partial_path = partial_path_of(&destination);
        fs::copy(chosen, &partial_path)?;
        fs::rename(&partial_path, &destination)?;
        Ok(())
    }
}

/// `url`의 파일을 `destination`에 내려받는다. 받는 동안 `on_progress`가 불린다.
pub async fn download(
    url: &str,
    destination: &Path,
    mut on_progress: impl FnMut(DownloadProgress),
) -> Result<(), ModelFileError> {
    let client = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .build()?;
    let mut response = client.get(url).send().await?.error_for_status()?;
    let total_bytes = response.content_length();

    if let Some(folder) = destination.parent() {
        fs::create_dir_all(folder)?;
    }
    let partial_path = partial_path_of(destination);
    let mut partial_file = File::create(&partial_path)?;
    // 받기 시작했음을 바로 알린다. 전체 크기도 이때부터 알 수 있다.
    on_progress(DownloadProgress {
        downloaded_bytes: 0,
        total_bytes,
    });

    let mut downloaded_bytes = 0;
    let mut reported_bytes = 0;
    while let Some(bytes) = response.chunk().await? {
        partial_file.write_all(&bytes)?;
        downloaded_bytes += bytes.len() as u64;
        if downloaded_bytes - reported_bytes >= REPORT_EVERY_BYTES {
            reported_bytes = downloaded_bytes;
            on_progress(DownloadProgress {
                downloaded_bytes,
                total_bytes,
            });
        }
    }
    partial_file.flush()?;
    drop(partial_file);

    if total_bytes.is_some_and(|total| total != downloaded_bytes) {
        return Err(ModelFileError::Incomplete);
    }
    if !starts_like_a_model(&partial_path)? {
        // 모델이 아닌 것을 남겨 둘 이유가 없다. 지우지 못해도 다음에 받을 때 덮어쓴다.
        let _ = fs::remove_file(&partial_path);
        return Err(ModelFileError::DownloadedSomethingElse);
    }
    on_progress(DownloadProgress {
        downloaded_bytes,
        total_bytes,
    });
    fs::rename(&partial_path, destination)?;
    Ok(())
}

fn partial_path_of(destination: &Path) -> PathBuf {
    destination.with_extension("part")
}

/// 파일의 앞부분을 읽어 Whisper 모델 파일인지 본다.
fn starts_like_a_model(path: &Path) -> io::Result<bool> {
    let mut first_bytes = Vec::new();
    File::open(path)?.take(8).read_to_end(&mut first_bytes)?;
    Ok(whisper_files::is_model_file(&first_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// 모델 파일처럼 시작하는, 크기가 `size`인 내용.
    fn model_bytes(size: usize) -> Vec<u8> {
        let mut bytes = b"lmgg".to_vec();
        bytes.resize(size, 7);
        bytes
    }

    /// `response`로 답하는 가짜 서버를 띄우고 그 파일의 주소를 돌려준다.
    async fn server_with_model(response: ResponseTemplate) -> (MockServer, String) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/ggml-test.bin"))
            .respond_with(response)
            .mount(&server)
            .await;
        let url = format!("{}/ggml-test.bin", server.uri());
        (server, url)
    }

    #[tokio::test]
    async fn downloads_the_file_and_leaves_no_partial_file() {
        let model = model_bytes(3 * 1024 * 1024);
        let (_server, url) =
            server_with_model(ResponseTemplate::new(200).set_body_bytes(model.clone())).await;
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("models").join("ggml-test.bin");

        download(&url, &destination, |_| {}).await.unwrap();

        assert_eq!(fs::read(&destination).unwrap(), model);
        assert!(!destination.with_extension("part").exists());
    }

    #[tokio::test]
    async fn reports_progress_up_to_the_full_size() {
        let size = 3 * 1024 * 1024;
        let (_server, url) =
            server_with_model(ResponseTemplate::new(200).set_body_bytes(model_bytes(size))).await;
        let folder = tempfile::tempdir().unwrap();
        let mut reports = Vec::new();

        download(&url, &folder.path().join("ggml-test.bin"), |progress| {
            reports.push(progress)
        })
        .await
        .unwrap();

        assert_eq!(
            reports.last(),
            Some(&DownloadProgress {
                downloaded_bytes: size as u64,
                total_bytes: Some(size as u64),
            })
        );
        let downloaded: Vec<u64> = reports
            .iter()
            .map(|report| report.downloaded_bytes)
            .collect();
        assert!(downloaded.is_sorted(), "{downloaded:?}");
    }

    #[tokio::test]
    async fn a_missing_model_is_an_error_and_creates_no_file() {
        let (_server, url) = server_with_model(ResponseTemplate::new(404)).await;
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("ggml-test.bin");

        let result = download(&url, &destination, |_| {}).await;

        assert!(matches!(result, Err(ModelFileError::Network(_))));
        assert!(!destination.exists());
    }

    #[tokio::test]
    async fn a_block_page_served_instead_of_the_model_is_not_kept() {
        let block_page = "<!DOCTYPE html><title>Access denied</title>";
        let (_server, url) =
            server_with_model(ResponseTemplate::new(200).set_body_string(block_page)).await;
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("ggml-test.bin");

        let result = download(&url, &destination, |_| {}).await;

        assert!(matches!(
            result,
            Err(ModelFileError::DownloadedSomethingElse)
        ));
        assert!(!destination.exists());
        assert!(!destination.with_extension("part").exists());
    }

    #[tokio::test]
    #[ignore = "인터넷으로 실제 모델(148MB)을 내려받는다"]
    async fn the_smallest_real_model_downloads_from_the_default_host() {
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join(WhisperModel::Base.file_name());
        let url = whisper_files::download_url("", WhisperModel::Base);

        download(&url, &destination, |_| {}).await.unwrap();

        // 화면에 미리 알려주는 크기와 실제 파일의 크기가 같아야 한다.
        assert_eq!(
            fs::metadata(&destination).unwrap().len(),
            WhisperModel::Base.download_bytes()
        );
    }

    #[test]
    fn a_model_that_is_not_there_has_no_size() {
        let folder = tempfile::tempdir().unwrap();
        let models = ModelFolder::new(folder.path().join("models"));

        assert_eq!(models.installed_bytes(WhisperModel::Base), None);
    }

    #[test]
    fn an_imported_file_becomes_the_model_and_the_original_stays() {
        let folder = tempfile::tempdir().unwrap();
        let chosen = folder.path().join("내가 받은 파일.bin");
        fs::write(&chosen, model_bytes(1000)).unwrap();
        let models = ModelFolder::new(folder.path().join("models"));

        models.import(WhisperModel::Small, &chosen).unwrap();

        assert_eq!(models.installed_bytes(WhisperModel::Small), Some(1000));
        assert_eq!(
            models.file_of(WhisperModel::Small),
            folder.path().join("models").join("ggml-small.bin")
        );
        assert!(chosen.exists());
        // 다른 모델은 여전히 없다.
        assert_eq!(models.installed_bytes(WhisperModel::Base), None);
    }

    #[test]
    fn a_file_that_is_not_a_model_is_not_imported() {
        let folder = tempfile::tempdir().unwrap();
        let chosen = folder.path().join("notes.bin");
        fs::write(&chosen, "그냥 글").unwrap();
        let models = ModelFolder::new(folder.path().join("models"));

        let result = models.import(WhisperModel::Small, &chosen);

        assert!(matches!(result, Err(ModelFileError::ChoseSomethingElse)));
        assert_eq!(models.installed_bytes(WhisperModel::Small), None);
    }

    #[test]
    fn a_deleted_model_is_gone_and_deleting_again_is_fine() {
        let folder = tempfile::tempdir().unwrap();
        let chosen = folder.path().join("model.bin");
        fs::write(&chosen, model_bytes(1000)).unwrap();
        let models = ModelFolder::new(folder.path().join("models"));
        models.import(WhisperModel::Base, &chosen).unwrap();

        models.delete(WhisperModel::Base).unwrap();
        assert_eq!(models.installed_bytes(WhisperModel::Base), None);

        models.delete(WhisperModel::Base).unwrap();
    }
}
