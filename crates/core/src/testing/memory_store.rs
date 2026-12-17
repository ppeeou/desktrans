use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::ports::{MeetingStore, StoreError};

/// 디스크 대신 메모리에 폴더와 파일을 담아 두는 가짜 저장소.
///
/// 복제본들은 같은 내용을 가리킨다. 하나를 회의에 넘기고, 다른 하나로 결과를 들여다본다.
#[derive(Clone, Default)]
pub struct MemoryStore {
    /// 폴더 이름 → (파일 이름 → 내용).
    folders: Arc<Mutex<BTreeMap<String, BTreeMap<String, String>>>>,
}

impl MemoryStore {
    /// 지금 있는 폴더 이름들(이름순).
    pub fn folder_names(&self) -> Vec<String> {
        self.lock().keys().cloned().collect()
    }

    /// 파일의 내용. 폴더나 파일이 없으면 `None`.
    pub fn file(&self, folder: &str, file: &str) -> Option<String> {
        self.lock().get(folder)?.get(file).cloned()
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, BTreeMap<String, String>>> {
        self.folders
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl MeetingStore for MemoryStore {
    fn folder_exists(&self, folder: &str) -> bool {
        self.lock().contains_key(folder)
    }

    fn create_folder(&self, folder: &str) -> Result<(), StoreError> {
        self.lock().entry(folder.to_string()).or_default();
        Ok(())
    }

    fn write_file(&self, folder: &str, file: &str, contents: &str) -> Result<(), StoreError> {
        self.lock()
            .get_mut(folder)
            .ok_or_else(|| StoreError(format!("폴더가 없습니다: {folder}")))?
            .insert(file.to_string(), contents.to_string());
        Ok(())
    }

    fn rename_folder(&self, from: &str, to: &str) -> Result<(), StoreError> {
        let mut folders = self.lock();
        let files = folders
            .remove(from)
            .ok_or_else(|| StoreError(format!("폴더가 없습니다: {from}")))?;
        folders.insert(to.to_string(), files);
        Ok(())
    }

    fn remove_folder(&self, folder: &str) -> Result<(), StoreError> {
        self.lock().remove(folder);
        Ok(())
    }
}
