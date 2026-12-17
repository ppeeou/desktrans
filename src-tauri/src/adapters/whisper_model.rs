//! Whisper 모델 파일을 준비하는 어댑터.
//!
//! 모델은 수백 MB라 앱에 넣어 배포하지 않고, 처음 필요할 때 내려받아 앱 데이터 폴더에 둔다.
//!
//! 내려받는 동안에는 `.part`로 끝나는 임시 이름을 쓰고, 다 받은 뒤에 진짜 이름으로 바꾼다.
//! 그래서 진짜 이름의 파일이 있으면 언제나 온전한 파일이다.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use thiserror::Error;

/// whisper.cpp가 변환해 둔 모델을 배포하는 곳.
pub const MODEL_BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

/// 진행 상황을 이 정도 받을 때마다 알린다. 너무 자주 알리면 화면 갱신만 바빠진다.
const REPORT_EVERY_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    /// 전체 크기. 서버가 알려주지 않으면 없다.
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Error)]
pub enum ModelDownloadError {
    #[error("모델을 내려받을 수 없습니다: {0}")]
    Network(#[from] reqwest::Error),
    #[error("모델 파일을 저장할 수 없습니다: {0}")]
    Io(#[from] io::Error),
    #[error("모델을 받다가 연결이 끊겼습니다. 다시 시도해 주세요.")]
    Incomplete,
}

/// `url`의 파일을 `destination`에 내려받는다. 받는 동안 `on_progress`가 불린다.
pub async fn download(
    url: &str,
    destination: &Path,
    mut on_progress: impl FnMut(DownloadProgress),
) -> Result<(), ModelDownloadError> {
    let mut response = reqwest::get(url).await?.error_for_status()?;
    let total_bytes = response.content_length();

    if let Some(folder) = destination.parent() {
        fs::create_dir_all(folder)?;
    }
    let partial_path = destination.with_extension("part");
    let mut partial_file = File::create(&partial_path)?;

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
        return Err(ModelDownloadError::Incomplete);
    }
    on_progress(DownloadProgress {
        downloaded_bytes,
        total_bytes,
    });
    fs::rename(&partial_path, destination)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// `bytes`를 내주는 가짜 서버를 띄우고 그 파일의 주소를 돌려준다.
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
        let model_bytes = vec![7_u8; 3 * 1024 * 1024];
        let (_server, url) =
            server_with_model(ResponseTemplate::new(200).set_body_bytes(model_bytes.clone())).await;
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("models").join("ggml-test.bin");

        download(&url, &destination, |_| {}).await.unwrap();

        assert_eq!(fs::read(&destination).unwrap(), model_bytes);
        assert!(!destination.with_extension("part").exists());
    }

    #[tokio::test]
    async fn reports_progress_up_to_the_full_size() {
        let size = 3 * 1024 * 1024;
        let (_server, url) =
            server_with_model(ResponseTemplate::new(200).set_body_bytes(vec![0_u8; size])).await;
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

        assert!(matches!(result, Err(ModelDownloadError::Network(_))));
        assert!(!destination.exists());
    }
}
