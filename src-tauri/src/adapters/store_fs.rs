//! 회의 폴더를 디스크에 저장하는 어댑터.
//!
//! 모든 회의 폴더는 `root`(설정의 회의록 저장 폴더) 바로 아래에 만든다.

use std::fs;
use std::io;
use std::path::PathBuf;

use desktrans_core::ports::{MeetingStore, StoreError};

pub struct FsMeetingStore {
    root: PathBuf,
}

impl FsMeetingStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

impl MeetingStore for FsMeetingStore {
    fn folder_exists(&self, folder: &str) -> bool {
        self.root.join(folder).exists()
    }

    fn create_folder(&self, folder: &str) -> Result<(), StoreError> {
        fs::create_dir_all(self.root.join(folder)).map_err(store_error)
    }

    /// 임시 파일에 먼저 쓰고 이름을 바꾼다. 회의 중에 여러 번 덮어쓰는데,
    /// 쓰는 도중 앱이 죽어도 직전의 온전한 파일이 남게 하기 위해서다.
    fn write_file(&self, folder: &str, file: &str, contents: &str) -> Result<(), StoreError> {
        let path = self.root.join(folder).join(file);
        let temporary_path = self.root.join(folder).join(format!("{file}.tmp"));
        fs::write(&temporary_path, contents).map_err(store_error)?;
        fs::rename(&temporary_path, &path).map_err(store_error)
    }

    fn rename_folder(&self, from: &str, to: &str) -> Result<(), StoreError> {
        fs::rename(self.root.join(from), self.root.join(to)).map_err(store_error)
    }

    fn remove_folder(&self, folder: &str) -> Result<(), StoreError> {
        match fs::remove_dir_all(self.root.join(folder)) {
            // 이미 없다면 원하는 상태다.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result.map_err(store_error),
        }
    }
}

fn store_error(error: io::Error) -> StoreError {
    StoreError(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_in(folder: &tempfile::TempDir) -> FsMeetingStore {
        // 출력 폴더 자체가 아직 없는 첫 실행 상황.
        FsMeetingStore::new(folder.path().join("desktrans"))
    }

    #[test]
    fn creates_the_folder_and_the_output_root_if_needed() {
        let disk = tempfile::tempdir().unwrap();
        let store = store_in(&disk);
        assert!(!store.folder_exists("회의"));

        store.create_folder("회의").unwrap();

        assert!(store.folder_exists("회의"));
        assert!(disk.path().join("desktrans").join("회의").is_dir());
    }

    #[test]
    fn writing_a_file_again_replaces_it_and_leaves_no_temporary_file() {
        let disk = tempfile::tempdir().unwrap();
        let store = store_in(&disk);
        store.create_folder("회의").unwrap();

        store.write_file("회의", "회의록.md", "처음").unwrap();
        store.write_file("회의", "회의록.md", "나중").unwrap();

        let folder = disk.path().join("desktrans").join("회의");
        assert_eq!(
            fs::read_to_string(folder.join("회의록.md")).unwrap(),
            "나중"
        );
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn renaming_a_folder_keeps_its_files() {
        let disk = tempfile::tempdir().unwrap();
        let store = store_in(&disk);
        store.create_folder("진행중").unwrap();
        store.write_file("진행중", "회의록.md", "내용").unwrap();

        store.rename_folder("진행중", "출시 일정 회의").unwrap();

        assert!(!store.folder_exists("진행중"));
        let renamed = disk.path().join("desktrans").join("출시 일정 회의");
        assert_eq!(
            fs::read_to_string(renamed.join("회의록.md")).unwrap(),
            "내용"
        );
    }

    #[test]
    fn removing_a_folder_removes_its_files_and_tolerates_a_missing_folder() {
        let disk = tempfile::tempdir().unwrap();
        let store = store_in(&disk);
        store.create_folder("회의").unwrap();
        store.write_file("회의", "회의록.md", "내용").unwrap();

        store.remove_folder("회의").unwrap();
        store.remove_folder("회의").unwrap();

        assert!(!store.folder_exists("회의"));
    }

    #[test]
    fn writing_into_a_missing_folder_is_an_error() {
        let disk = tempfile::tempdir().unwrap();

        let result = store_in(&disk).write_file("없는 폴더", "회의록.md", "내용");

        assert!(result.is_err());
    }
}
