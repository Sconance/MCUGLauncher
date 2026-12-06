use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
};

use tauri::State;

use crate::{
    core::instance_mods,
    demo::{Data, StateResource},
    model::{ApiError, ModInfo, ResourceKeyInfo, ResourceSnapshot, SavedInfo},
    state::Backend,
};

fn registered_instance_path(data: &Data, instance_id: &str) -> Result<PathBuf, ApiError> {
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
    Ok(PathBuf::from(path))
}

pub(super) fn game_dir(data: &Data, instance_id: &str) -> Result<PathBuf, ApiError> {
    let path = registered_instance_path(data, instance_id)?;
    instance_mods::game_dir(&path).map_err(|failure| file_error("instanceId", failure))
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
pub async fn list_instance_mods(
    backend: State<'_, Backend>,
    instance_id: String,
) -> Result<ResourceSnapshot, ApiError> {
    list_with_scanner(&backend, &instance_id, instance_mods::scan).await
}

async fn list_with_scanner(
    backend: &Backend,
    instance_id: &str,
    scan: impl Fn(&Path) -> io::Result<Vec<ModInfo>> + Clone + Send + 'static,
) -> Result<ResourceSnapshot, ApiError> {
    for _ in 0..2 {
        let (path, epoch, revision) = {
            let data = backend.data.lock().unwrap();
            (
                registered_instance_path(&data, instance_id)?,
                data.epoch.clone(),
                data.revisions.instance_mods,
            )
        };

        let scan = scan.clone();
        let items = tauri::async_runtime::spawn_blocking(move || {
            let root = instance_mods::game_dir(&path)?;
            scan(&root)
        })
        .await
        .map_err(|failure| ApiError {
            code: "INTERNAL_ERROR".into(),
            message: failure.to_string(),
            retryable: false,
            field_errors: Default::default(),
        })?;

        let data = backend.data.lock().unwrap();
        if data.epoch == epoch && data.revisions.instance_mods == revision {
            let items = items.map_err(|failure| file_error("instanceId", failure))?;
            return Ok(data.resource_snapshot(revision, items));
        }
    }

    Err(ApiError {
        code: "BUSY".into(),
        message: "模组目录正在变化，请重试".into(),
        retryable: true,
        field_errors: Default::default(),
    })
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

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::{Arc, Mutex, mpsc},
        thread,
        time::Duration,
    };

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn scan_releases_backend_lock_and_retries_after_mod_revision_changes() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("game");
        let instance = root.join("versions").join("test");
        fs::create_dir_all(&instance).unwrap();
        fs::create_dir(root.join("mods")).unwrap();
        let backend =
            Arc::new(Backend::open(temp.path().join("config"), || Ok(root.clone())).unwrap());
        let instance_id = format!("local:{}", instance.display());
        {
            let mut data = backend.data.lock().unwrap();
            let mut item = Data::demo().state.instances.remove(0);
            item.id = instance_id.clone();
            item.is_placeholder = false;
            data.state.instances = vec![item];
            data.state.selected_instance_id = None;
        }

        let (started_tx, started_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let first_scan = Arc::new(Mutex::new(Some(resume_rx)));
        let scan = move |root: &Path| {
            let first_scan = first_scan.lock().unwrap().take();
            let items = instance_mods::scan(root)?;
            if let Some(resume_rx) = first_scan {
                assert!(items.is_empty());
                started_tx.send(()).unwrap();
                resume_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            Ok(items)
        };
        let worker_backend = Arc::clone(&backend);
        let worker = thread::spawn(move || {
            tauri::async_runtime::block_on(list_with_scanner(&worker_backend, &instance_id, scan))
        });

        started_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let (epoch, revision) = {
            let mut data = backend
                .data
                .try_lock()
                .expect("global lock held during scan");
            fs::write(root.join("mods").join("example.jar"), b"test fixture").unwrap();
            data.touch(StateResource::InstanceMods);
            (data.epoch.clone(), data.revisions.instance_mods)
        };
        resume_tx.send(()).unwrap();
        let snapshot = worker.join().unwrap().unwrap();
        assert_eq!(snapshot.epoch, epoch);
        assert_eq!(snapshot.revision, revision);
        let items = snapshot.data.as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["file"], "example.jar");
    }
}
