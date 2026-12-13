//! 存档跟随实际启动目录，共享目录中的实例共用备份。
use super::{
    instance_mods::game_dir,
    maintenance::{failure, run},
};
use crate::{
    core::saves,
    model::{ApiError, SaveBackupInfo, SavedInfo},
    state::Backend,
};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

fn selected(backend: &Backend) -> Result<Option<PathBuf>, ApiError> {
    let data = backend.data.lock().unwrap();
    data.state
        .selected_instance_id
        .as_deref()
        .map(|id| game_dir(&data, id))
        .transpose()
}

fn required(backend: &Backend) -> Result<PathBuf, ApiError> {
    selected(backend)?
        .ok_or_else(|| ApiError::validation("请先选择实例。", "instanceId", "当前没有选中实例。"))
}

#[tauri::command]
pub async fn list_save_backups(app: AppHandle) -> Result<Vec<SaveBackupInfo>, ApiError> {
    tauri::async_runtime::spawn_blocking(move || {
        let backend = app.state::<Backend>();
        let Some(game) = selected(&backend)? else {
            return Ok(Vec::new());
        };
        saves::list(backend.config_dir(), &game).map_err(failure)
    })
    .await
    .map_err(|e| failure(std::io::Error::other(e)))?
}

#[tauri::command]
pub async fn backup_saves(app: AppHandle) -> Result<SavedInfo, ApiError> {
    run(app, |backend| {
        let (id, count) =
            saves::backup(backend.config_dir(), &required(backend)?).map_err(failure)?;
        let message = format!("已备份 {count} 个世界。");
        backend.data.lock().unwrap().log(&message);
        Ok(SavedInfo::changed(message, vec![], vec![id]))
    })
    .await
}

#[tauri::command]
pub async fn restore_save(
    app: AppHandle,
    id: String,
    world: String,
) -> Result<SavedInfo, ApiError> {
    run(app, move |backend| {
        let name = saves::restore(backend.config_dir(), &required(backend)?, &id, &world)
            .map_err(failure)?;
        backend.data.lock().unwrap().log("存档已恢复。");
        Ok(SavedInfo::changed(
            format!("已恢复到 saves/{name}。"),
            vec![],
            vec![id],
        ))
    })
    .await
}
