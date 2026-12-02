use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
};

use tauri::State;

use crate::{
    core::instance_mods,
    demo::{Data, StateResource},
    model::{ApiError, ResourceKeyInfo, ResourceSnapshot, SavedInfo},
    state::Backend,
};

pub(super) fn game_dir(data: &Data, instance_id: &str) -> Result<PathBuf, ApiError> {
    if !data
        .state
        .instances
        .iter()
        .any(|item| item.id == instance_id && !item.is_placeholder)
    {
        return Err(file_error(
            "instanceId",
            io::Error::new(io::ErrorKind::NotFound, "本地实例不存在。"),
        ));
    }
    let path = instance_id.strip_prefix("local:").ok_or_else(|| {
        ApiError::validation("无法定位本地实例。", "instanceId", "实例 ID 缺少本地路径。")
    })?;
    instance_mods::game_dir(Path::new(path)).map_err(|failure| file_error("instanceId", failure))
}

// 保留给外部调用方，供未来接入。
#[allow(dead_code)]
pub(super) fn install_target(
    data: &Data,
    filename: &str,
) -> Result<(String, PathBuf, PathBuf), ApiError> {
    let instance_id = data.state.selected_instance_id.as_ref().ok_or_else(|| {
        ApiError::validation("请先选择实例。", "instanceId", "安装模组需要选择本地实例。")
    })?;
    let root = game_dir(data, instance_id)?;
    let destination = instance_mods::install_destination(&root, OsStr::new(filename))
        .map_err(|failure| file_error("filename", failure))?;
    Ok((instance_id.clone(), root, destination))
}

pub(super) fn resource(instance_id: String) -> ResourceKeyInfo {
    ResourceKeyInfo {
        kind: "instanceMods".into(),
        instance_id: Some(instance_id),
    }
}

pub(super) fn file_error(field: &str, failure: io::Error) -> ApiError {
    let code = match failure.kind() {
        io::ErrorKind::InvalidInput => {
            return ApiError::validation("无法操作实例模组。", field, failure.to_string());
        }
        io::ErrorKind::NotFound => "NOT_FOUND",
        io::ErrorKind::AlreadyExists => "CONFLICT",
        _ => "IO_ERROR",
    };
    ApiError {
        code: code.into(),
        message: failure.to_string(),
        retryable: code == "IO_ERROR",
        field_errors: Default::default(),
    }
}

#[tauri::command]
pub fn list_instance_mods(
    backend: State<'_, Backend>,
    instance_id: String,
) -> Result<ResourceSnapshot, ApiError> {
    let data = backend.data.lock().unwrap();
    let root = game_dir(&data, &instance_id)?;
    let items = instance_mods::scan(&root).map_err(|failure| file_error("instanceId", failure))?;
    Ok(data.resource_snapshot(data.revisions.instance_mods, items))
}

#[tauri::command]
pub fn toggle_mod(
    backend: State<'_, Backend>,
    instance_id: String,
    mod_id: String,
    enabled: bool,
) -> Result<SavedInfo, ApiError> {
    let mut data = backend.data.lock().unwrap();
    let root = game_dir(&data, &instance_id)?;
    let (id, changed) = instance_mods::toggle(&root, &mod_id, enabled)
        .map_err(|failure| file_error("modId", failure))?;
    if changed {
        data.touch(StateResource::InstanceMods);
    }
    Ok(SavedInfo::changed(
        if enabled {
            "模组已启用。"
        } else {
            "模组已禁用。"
        },
        vec![resource(instance_id)],
        vec![id],
    ))
}

#[tauri::command]
pub fn delete_mod(
    backend: State<'_, Backend>,
    instance_id: String,
    mod_id: String,
) -> Result<SavedInfo, ApiError> {
    let mut data = backend.data.lock().unwrap();
    let root = game_dir(&data, &instance_id)?;
    instance_mods::delete(&root, &mod_id).map_err(|failure| file_error("modId", failure))?;
    data.touch(StateResource::InstanceMods);
    Ok(SavedInfo::changed(
        "模组已删除。",
        vec![resource(instance_id)],
        vec![mod_id],
    ))
}
