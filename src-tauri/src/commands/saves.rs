//! 存档备份和恢复命令。

use tauri::{AppHandle, State};

use crate::{
    model::{ApiError, SaveBackupInfo, SavedInfo},
    state::Backend,
};

/// 列出本机存档备份。
#[tauri::command]
pub fn list_save_backups() -> Vec<SaveBackupInfo> {
    // 备份功能尚未启用，没有可恢复的存档。
    Vec::new()
}

/// 立即备份当前实例存档。
#[tauri::command]
#[allow(unused_variables)]
pub fn backup_saves(app: AppHandle, backend: State<'_, Backend>) -> Result<SavedInfo, ApiError> {
    Err(ApiError::unsupported("backup_saves"))
}

/// 从指定备份恢复某个世界。
#[tauri::command]
#[allow(unused_variables)]
pub fn restore_save(id: String, world: String) -> Result<SavedInfo, ApiError> {
    Err(ApiError::unsupported("restore_save"))
}
