//! 模组下载令牌、后台任务和安全落盘。

use std::{
    collections::HashMap,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use tauri::{AppHandle, Manager, State};

use super::{generated_id, instance_mods};
use crate::{
    core::{
        file_download::{FileIntegrity, stage_file, verify_file},
        instance_mods as mod_files,
        mod_sources::{ModVersion, download_client},
        paths::{same_filename, validate_filename},
    },
    model::{ApiError, ResourceKeyInfo, SavedInfo, TaskInfo, TaskProgressInfo},
    runtime::{Data, StateResource},
    schema_dto::generated::tasks::{
        ResourceKeyInfo as TaskResource, TaskInfoError, TaskResultInfo,
    },
    state::Backend,
};

const TOKEN_LIFETIME: Duration = Duration::from_secs(600);

#[derive(Default)]
pub(crate) struct ModDownloadState {
    plans: HashMap<String, (Instant, Vec<ModVersion>)>,
    active: HashMap<PathBuf, String>,
}

impl ModDownloadState {
    pub(super) fn remember(&mut self, versions: Vec<ModVersion>) -> String {
        let token = generated_id("mod-versions");
        let now = Instant::now();
        self.plans
            .retain(|_, (time, _)| now.duration_since(*time) < TOKEN_LIFETIME);
        self.plans.insert(token.clone(), (now, versions));
        token
    }

    fn version(&self, token: &str, version_id: &str) -> Result<ModVersion, ApiError> {
        let (_, versions) = self
            .plans
            .get(token)
            .filter(|(created, _)| created.elapsed() < TOKEN_LIFETIME)
            .ok_or_else(|| error("PLAN_EXPIRED", "版本列表已过期，请重新读取。"))?;
        versions
            .iter()
            .find(|version| version.id == version_id)
            .cloned()
            .ok_or_else(|| error("NOT_FOUND", "该版本不在本次查询结果内。"))
    }
}

#[tauri::command]
pub fn queue_content_version(
    app: AppHandle,
    backend: State<'_, Backend>,
    token: String,
    version_id: String,
    mode: Option<String>,
    path: Option<String>,
    instance_id: Option<String>,
) -> Result<SavedInfo, ApiError> {
    let _change = backend.begin_file_change()?;
    if !token.starts_with("mod-versions-") {
        return Err(ApiError::unsupported("queue_content_version"));
    }
    let local_folder = match mode.as_deref() {
        Some("instance") => None,
        Some("local") => Some(local_folder(path.as_deref())?),
        _ => {
            return Err(error(
                "UNSUPPORTED",
                "不支持的下载模式，请选择安装到实例或下载到目录。",
            ));
        }
    };
    let raw_id = if local_folder.is_none() {
        Some(
            instance_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| {
                    ApiError::validation("无法安装模组。", "instanceId", "请选择目标实例。")
                })?,
        )
    } else {
        None
    };

    let mut store = backend.mod_downloads.lock().unwrap();
    let version = store.version(&token, &version_id)?;
    let mut data = backend.data.lock().unwrap();
    let (destination, instance, target_label) = if let Some(folder) = local_folder {
        (folder.join(&version.file.filename), None, None)
    } else {
        let raw_id = raw_id.expect("instance mode has a validated ID");
        let (instance_dir, label) = resolve_instance(&data, raw_id)?;
        let root = mod_files::game_dir(&instance_dir)
            .map_err(|failure| instance_mods::file_error("instanceId", failure))?;
        let destination = mod_files::install_destination(&root, OsStr::new(&version.file.filename))
            .map_err(|failure| instance_mods::file_error("filename", failure))?;
        (destination, Some((raw_id.to_string(), root)), Some(label))
    };
    if let Some((_, task_id)) = store.active.iter().find(|(active, _)| {
        *active == &destination
            || (instance.is_some()
                && active.parent() == destination.parent()
                && active
                    .file_name()
                    .zip(destination.file_name())
                    .is_some_and(|(left, right)| same_filename(left, right)))
    }) {
        return Err(error("BUSY", format!("此文件已有下载任务（{task_id}）。")));
    }
    let id = generated_id("download-mod");
    let now = timestamp();
    let task_name = match &target_label {
        Some(label) => format!("安装 {} → {}", version.name, label),
        None => format!("下载 {}", version.name),
    };
    let mut changed = vec![ResourceKeyInfo {
        kind: "tasks".into(),
        instance_id: None,
    }];
    let target_instance_id = instance.as_ref().map(|(id, _)| id.clone());
    if let Some(instance_id) = &target_instance_id {
        changed.push(instance_mods::resource(instance_id.clone()));
    }
    data.tasks.insert(
        0,
        TaskInfo {
            id: id.clone(),
            name: task_name,
            kind: "downloadMod".into(),
            instance_id: target_instance_id,
            status: "queued".into(),
            phase: "waiting".into(),
            created_at: now.clone(),
            updated_at: now,
            ..Default::default()
        },
    );
    store.active.insert(destination.clone(), id.clone());
    let worker_id = id.clone();
    let worker_destination = destination.clone();
    if let Err(failure) = thread::Builder::new()
        .name("mod-download".into())
        .spawn(move || {
            run(
                &app,
                &worker_id,
                &worker_destination,
                &version,
                instance.as_ref(),
            );
        })
    {
        data.tasks.retain(|task| task.id != id);
        store.active.remove(&destination);
        return Err(error("INTERNAL_ERROR", failure));
    }
    data.touch(StateResource::Tasks);
    let message = match target_label {
        Some(label) => format!("已提交安装到实例「{label}」。"),
        None => "模组下载已提交。".into(),
    };
    Ok(SavedInfo::changed(message, changed, vec![id]))
}

fn resolve_instance(data: &Data, raw_id: &str) -> Result<(PathBuf, String), ApiError> {
    let known = data.state.instances.iter().find(|item| item.id == raw_id);
    let instance_dir = match (raw_id.strip_prefix("local:"), known) {
        (_, Some(item)) if item.is_placeholder => {
            return Err(error("NOT_FOUND", "未找到目标实例。"));
        }
        (Some(path), _) => PathBuf::from(path),
        (None, Some(item)) => {
            validate_filename(OsStr::new(&item.name))
                .map_err(|_| error("NOT_FOUND", "无法定位该实例的本地路径。"))?;
            Path::new(data.state.config.root())
                .join("versions")
                .join(&item.name)
        }
        (None, None) => return Err(error("NOT_FOUND", "未找到目标实例。")),
    };
    if !instance_dir.is_absolute() || !instance_dir.is_dir() {
        return Err(error("NOT_FOUND", "目标实例目录不存在。"));
    }
    let label = known
        .map(|item| item.display_name.clone())
        .unwrap_or_else(|| {
            instance_dir
                .file_name()
                .and_then(OsStr::to_str)
                .unwrap_or("实例")
                .to_string()
        });
    Ok((instance_dir, label))
}

fn local_folder(path: Option<&str>) -> Result<PathBuf, ApiError> {
    let folder = path
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| ApiError::validation("无法下载模组。", "path", "请选择下载目录。"))?;
    let folder = folder.canonicalize().map_err(io_error)?;
    if !folder.is_dir() {
        return Err(ApiError::validation(
            "无法下载模组。",
            "path",
            "目标不是目录。",
        ));
    }
    Ok(folder)
}

fn run(
    app: &AppHandle,
    task_id: &str,
    destination: &Path,
    version: &ModVersion,
    instance: Option<&(String, PathBuf)>,
) {
    let backend = app.state::<Backend>();
    let result = stage_and_publish(
        &backend,
        task_id,
        destination,
        version,
        instance.map(|(_, root)| root.as_path()),
    );
    let mut store = backend.mod_downloads.lock().unwrap();
    let mut data = backend.data.lock().unwrap();
    store.active.remove(destination);
    let Some(task) = data.tasks.iter_mut().find(|task| task.id == task_id) else {
        return;
    };
    if task.status == "cancelling" {
        task.status = "cancelled".into();
    } else if let Err(failure) = result {
        task.status = "failed".into();
        task.error = Some(TaskInfoError {
            code: failure.code,
            message: failure.message,
            retryable: failure.retryable,
            field_errors: failure.field_errors,
        });
    } else {
        task.status = "succeeded".into();
        task.progress = Some(TaskProgressInfo {
            completed: version.file.size,
            total: Some(version.file.size),
            unit: "bytes".into(),
        });
        task.result = Some(TaskResultInfo {
            changed: instance
                .into_iter()
                .map(|(id, _)| TaskResource {
                    kind: "instanceMods".into(),
                    instance_id: Some(id.clone()),
                })
                .collect(),
            entity_ids: vec![version.id.clone()],
        });
    }
    task.phase = task.status.clone();
    task.updated_at = timestamp();
    data.touch(StateResource::Tasks);
}

fn stage_and_publish(
    backend: &Backend,
    task_id: &str,
    destination: &Path,
    version: &ModVersion,
    instance_root: Option<&Path>,
) -> Result<(), ApiError> {
    phase(backend, task_id, "downloading")?;
    let file = &version.file;
    let integrity = FileIntegrity {
        size: Some(file.size),
        sha1: &file.sha1,
    };
    if instance_root.is_none() {
        match fs::symlink_metadata(destination) {
            Ok(metadata) if metadata.is_file() && verify_file(destination, &integrity).is_ok() => {
                return phase(backend, task_id, "committing");
            }
            Ok(_) => return Err(error("CONFLICT", "目标目录已有同名文件。")),
            Err(failure) if failure.kind() == io::ErrorKind::NotFound => {}
            Err(failure) => return Err(io_error(failure)),
        }
    }
    let folder = destination.parent().expect("validated absolute path");
    let client =
        download_client().map_err(|failure| error("NETWORK_ERROR", failure.without_url()))?;
    let staged = match instance_root {
        Some(root) => mod_files::stage_install(root, &client, file.url.as_str(), &integrity),
        None => stage_file(&client, file.url.as_str(), folder, &integrity),
    }
    .map_err(io_error)?;
    phase(backend, task_id, "committing")?;
    if let Some(root) = instance_root {
        let mut data = backend.data.lock().unwrap();
        mod_files::publish(root, destination, staged)
            .map_err(|failure| instance_mods::file_error("filename", failure))?;
        data.touch(StateResource::InstanceMods);
        return Ok(());
    }
    staged
        .persist_noclobber(destination)
        .map_err(|failure| io_error(failure.error))?;
    Ok(())
}

fn phase(backend: &Backend, task_id: &str, phase: &str) -> Result<(), ApiError> {
    loop {
        let mut data = backend.data.lock().unwrap();
        let task = data
            .tasks
            .iter_mut()
            .find(|task| task.id == task_id)
            .ok_or_else(|| error("NOT_FOUND", "下载任务不存在。"))?;
        match task.status.as_str() {
            "cancelling" => return Err(error("CONFLICT", "模组下载已取消。")),
            "paused" => {
                drop(data);
                thread::sleep(Duration::from_millis(100));
            }
            _ => {
                task.status = "running".into();
                task.phase = phase.into();
                task.updated_at = timestamp();
                data.touch(StateResource::Tasks);
                return Ok(());
            }
        }
    }
}

fn timestamp() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn io_error(failure: io::Error) -> ApiError {
    let code = match failure.kind() {
        io::ErrorKind::AlreadyExists => "CONFLICT",
        _ if failure
            .get_ref()
            .is_some_and(|source| source.is::<reqwest::Error>()) =>
        {
            "NETWORK_ERROR"
        }
        _ => "IO_ERROR",
    };
    error(code, failure)
}

pub(super) fn error(code: &str, failure: impl std::fmt::Display) -> ApiError {
    ApiError {
        code: code.into(),
        message: failure.to_string(),
        retryable: matches!(code, "NETWORK_ERROR" | "INTERNAL_ERROR" | "IO_ERROR"),
        field_errors: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    use super::*;
    use crate::core::mod_sources::ModFile;

    #[test]
    fn resolves_explicit_instance_ids_and_labels() {
        let directory = tempfile::tempdir().unwrap();
        let game = directory.path().join("game");
        let backend = Backend::open(directory.path().join("data"), || Ok(game.clone())).unwrap();
        let instance_dir = game.join("versions").join("test");
        fs::create_dir_all(&instance_dir).unwrap();
        let mut data = backend.data.lock().unwrap();
        data.state.instances.push(crate::model::InstanceInfo {
            id: "registered".into(),
            name: "test".into(),
            display_name: "Test instance".into(),
            minecraft: "1.21.4".into(),
            loader: "fabric".into(),
            mods: 0,
            updates: 0,
            is_placeholder: false,
        });
        let (path, label) = resolve_instance(&data, "registered").unwrap();
        assert_eq!(path, instance_dir);
        assert_eq!(label, "Test instance");

        let local_id = format!("local:{}", instance_dir.display());
        let (path, label) = resolve_instance(&data, &local_id).unwrap();
        assert_eq!(path, instance_dir);
        assert_eq!(label, "test");
        assert_eq!(
            resolve_instance(&data, "missing").unwrap_err().code,
            "NOT_FOUND"
        );
    }

    #[test]
    fn publishes_verified_file_and_preserves_conflicts() {
        let directory = tempfile::tempdir().unwrap();
        let backend = Backend::open(directory.path().join("data"), || {
            Ok(directory.path().join("game"))
        })
        .unwrap();
        backend.data.lock().unwrap().tasks.push(TaskInfo {
            id: "task".into(),
            status: "queued".into(),
            ..Default::default()
        });
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mod.jar", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                request.extend(byte);
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc")
                .unwrap();
        });
        let version = ModVersion {
            id: "provider:version".into(),
            name: "Example mod".into(),
            file: ModFile {
                filename: "mod.jar".into(),
                url: reqwest::Url::parse(&url).unwrap(),
                size: 3,
                sha1: "a9993e364706816aba3e25717850c26c9cd0d89d".into(),
            },
            game_versions: vec!["1.21.4".into()],
            loaders: vec!["fabric".into()],
            version_type: "release".into(),
        };
        let destination = directory.path().join("mod.jar");
        fs::write(&destination, b"old").unwrap();
        let failure =
            stage_and_publish(&backend, "task", &destination, &version, None).unwrap_err();
        assert_eq!(failure.code, "CONFLICT");
        assert_eq!(fs::read(&destination).unwrap(), b"old");

        fs::remove_file(&destination).unwrap();
        stage_and_publish(&backend, "task", &destination, &version, None).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), b"abc");
        server.join().unwrap();
    }
    #[test]
    fn installs_only_after_verification_and_preserves_an_existing_jar() {
        let directory = tempfile::tempdir().unwrap();
        let backend = Backend::open(directory.path().join("data"), || {
            Ok(directory.path().join("game"))
        })
        .unwrap();
        backend.data.lock().unwrap().tasks.push(TaskInfo {
            id: "task".into(),
            status: "queued".into(),
            ..Default::default()
        });
        let game = directory.path().join("game");
        let version_dir = game.join("versions").join("test");
        fs::create_dir_all(&version_dir).unwrap();
        let root = mod_files::game_dir(&version_dir).unwrap();
        let destination =
            mod_files::install_destination(&root, std::ffi::OsStr::new("mod.jar")).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mod.jar", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for bytes in [b"bad", b"abc", b"abc"] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    request.extend(byte);
                }
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\n")
                    .unwrap();
                stream.write_all(bytes).unwrap();
            }
        });
        let version = ModVersion {
            id: "provider:version".into(),
            name: "Example mod".into(),
            file: ModFile {
                filename: "mod.jar".into(),
                url: reqwest::Url::parse(&url).unwrap(),
                size: 3,
                sha1: "a9993e364706816aba3e25717850c26c9cd0d89d".into(),
            },
            game_versions: vec!["1.21.4".into()],
            loaders: vec!["fabric".into()],
            version_type: "release".into(),
        };
        let install = || stage_and_publish(&backend, "task", &destination, &version, Some(&root));
        assert_eq!(install().unwrap_err().code, "IO_ERROR");
        assert_eq!(
            fs::read_dir(destination.parent().unwrap()).unwrap().count(),
            0
        );
        let before = backend.data.lock().unwrap().revisions.instance_mods;
        install().unwrap();
        assert_eq!(
            backend.data.lock().unwrap().revisions.instance_mods,
            before + 1
        );
        assert_eq!(install().unwrap_err().code, "CONFLICT");
        assert_eq!(fs::read(&destination).unwrap(), b"abc");
        assert_eq!(
            fs::read_dir(destination.parent().unwrap()).unwrap().count(),
            1
        );
        server.join().unwrap();
    }
}
