//! Minecraft 原版和加载器的版本查询与安装任务。

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use tauri::{AppHandle, Manager, State};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::generated_id;
use crate::{
    core::{
        forge,
        game_sources::available_versions,
        meta_loader::MetaLoader,
        neoforge,
        vanilla_download::{download_vanilla_as, safe_component},
        wiki_themes::load_or_refresh_themes,
    },
    demo::StateResource,
    local_instances,
    model::{
        ApiError, LoaderListInfo, ResourceKeyInfo, SavedInfo, TaskInfo, TaskProgressInfo,
        VanillaVersionInfo,
    },
    schema_dto::generated::tasks::{
        ResourceKeyInfo as TaskResourceKey, TaskInfoError, TaskResultInfo,
    },
    state::Backend,
};

/// 读取原版版本清单。
#[tauri::command]
pub async fn list_vanilla_versions() -> Result<Vec<VanillaVersionInfo>, ApiError> {
    tauri::async_runtime::spawn_blocking(|| {
        let client = minecraft_client()?;
        Ok(available_versions(&client)
            .map_err(|error| download_error("NETWORK_ERROR", error))?
            .into_iter()
            .map(|version| VanillaVersionInfo {
                id: version.id,
                type_: version.kind,
                released: version.release_time,
            })
            .collect())
    })
    .await
    .map_err(|error| download_error("INTERNAL_ERROR", error))?
}

/// 从本地缓存或中文 Minecraft Wiki 读取原版版本主题映射。
#[tauri::command]
pub async fn list_vanilla_themes(
    app: AppHandle,
    force_refresh: Option<bool>,
) -> Result<BTreeMap<String, String>, ApiError> {
    let cache_dir = app
        .path()
        .app_cache_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("mcuglauncher"));
    let cache_path = cache_dir.join("vanilla_themes_v3.json");
    let force = force_refresh.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        load_or_refresh_themes(&cache_path, force)
            .map_err(|error| download_error("NETWORK_ERROR", error))
    })
    .await
    .map_err(|error| download_error("INTERNAL_ERROR", error))?
}

/// 提交原版安装任务；未指定 `instance_name` 时默认以版本 ID 作为目标实例名。
#[tauri::command]
pub fn install_vanilla(
    app: AppHandle,
    backend: State<'_, Backend>,
    minecraft_version: String,
    instance_name: Option<String>,
) -> Result<SavedInfo, ApiError> {
    if !safe_component(&minecraft_version) {
        return Err(ApiError::validation(
            "无法安装原版。",
            "minecraftVersion",
            "版本 ID 无效。",
        ));
    }
    let instance_name = normalize_instance_name(instance_name, "无法安装原版。")?;
    submit_install(
        app,
        backend,
        VersionInstall::Vanilla {
            version: minecraft_version,
            instance_name,
        },
    )
}

#[tauri::command]
pub async fn list_loaders(
    minecraft_version: String,
    loader: String,
) -> Result<LoaderListInfo, ApiError> {
    let Some(kind) = Loader::parse(&loader) else {
        return Ok(list_demo_loaders(minecraft_version, loader));
    };
    if !safe_component(&minecraft_version) {
        return Err(ApiError::validation(
            "无法读取加载器列表。",
            "minecraftVersion",
            "版本 ID 无效。",
        ));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let client = minecraft_client()?;
        let versions = match kind {
            Loader::NeoForge => neoforge::list_versions(&client, &minecraft_version),
            Loader::Forge => forge::list_versions(&client, &minecraft_version),
            Loader::Meta(loader) => loader.list_versions(&client, &minecraft_version),
        }
        .unwrap_or_else(|error| {
            eprintln!("[mcugl] 无法读取 {loader} 版本：{error}");
            Vec::new()
        });
        Ok(LoaderListInfo {
            minecraft_version,
            loader,
            versions,
        })
    })
    .await
    .map_err(|error| download_error("INTERNAL_ERROR", error))?
}

#[tauri::command]
pub fn install_loader(
    app: AppHandle,
    backend: State<'_, Backend>,
    minecraft_version: String,
    loader: String,
    loader_version: String,
    instance_name: Option<String>,
) -> Result<SavedInfo, ApiError> {
    let kind = Loader::parse(&loader).ok_or_else(|| ApiError::unsupported("install_loader"))?;
    if !safe_component(&minecraft_version)
        || !safe_component(&loader_version)
        || !kind.compatible(&minecraft_version, &loader_version)
    {
        return Err(ApiError::validation(
            format!("无法安装 {}。", kind.name()),
            "loaderVersion",
            "该加载器版本与 Minecraft 版本不兼容。",
        ));
    }
    let instance_name =
        normalize_instance_name(instance_name, &format!("无法安装 {}。", kind.name()))?;
    if instance_name
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case(&minecraft_version))
    {
        return Err(ApiError::validation(
            format!("无法安装 {}。", kind.name()),
            "instanceName",
            "带加载器的实例名称不能与原版版本号相同。",
        ));
    }
    submit_install(
        app,
        backend,
        VersionInstall::Modded {
            kind,
            minecraft_version,
            loader_version,
            instance_name,
        },
    )
}

fn normalize_instance_name(
    raw: Option<String>,
    error_message: &str,
) -> Result<Option<String>, ApiError> {
    let Some(name) = raw
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    if !safe_component(name) {
        return Err(ApiError::validation(
            error_message,
            "instanceName",
            "实例名称包含非法字符或不能用作目录名。",
        ));
    }
    Ok(Some(name.to_owned()))
}

#[derive(Clone, Copy)]
pub(super) enum Loader {
    NeoForge,
    Forge,
    Meta(MetaLoader),
}

impl Loader {
    fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "neoforge" => Some(Self::NeoForge),
            "forge" => Some(Self::Forge),
            "fabric" => Some(Self::Meta(MetaLoader::Fabric)),
            "quilt" => Some(Self::Meta(MetaLoader::Quilt)),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::NeoForge => "NeoForge",
            Self::Forge => "Forge",
            Self::Meta(loader) => loader.name(),
        }
    }

    fn compatible(self, game: &str, version: &str) -> bool {
        match self {
            Self::NeoForge => neoforge::compatible(game, version),
            Self::Forge => forge::supports_game(game) && forge::valid_version(version),
            Self::Meta(_) => true,
        }
    }

    fn profile_id(self, game: &str, version: &str) -> String {
        match self {
            Self::NeoForge => neoforge::profile_id(version),
            Self::Forge => forge::profile_id(game, version),
            Self::Meta(loader) => loader.profile_id(game, version),
        }
    }
}

pub(super) enum VersionInstall {
    Vanilla {
        version: String,
        instance_name: Option<String>,
    },
    Modded {
        kind: Loader,
        minecraft_version: String,
        loader_version: String,
        instance_name: Option<String>,
    },
}

fn submit_install(
    app: AppHandle,
    backend: State<'_, Backend>,
    request: VersionInstall,
) -> Result<SavedInfo, ApiError> {
    let version_id = request.profile();
    let (kind, title) = match &request {
        VersionInstall::Vanilla {
            version,
            instance_name,
        } => {
            let title = match instance_name {
                Some(name) if name != version => format!("安装 Minecraft {version}（{name}）"),
                _ => format!("安装 Minecraft {version}"),
            };
            ("installVanilla", title)
        }
        VersionInstall::Modded {
            kind,
            loader_version,
            instance_name,
            ..
        } => {
            let title = match instance_name {
                Some(name) => format!("安装 {} {loader_version}（{name}）", kind.name()),
                None => format!("安装 {} {loader_version}", kind.name()),
            };
            ("installLoader", title)
        }
    };
    let root = PathBuf::from(backend.data.lock().unwrap().state.config.root());
    if !root.is_absolute() {
        return Err(ApiError::validation(
            "无法安装游戏版本。",
            "root",
            "请先选择游戏目录。",
        ));
    }
    fs::create_dir_all(&root).map_err(|error| download_error("IO_ERROR", error))?;
    let root = root
        .canonicalize()
        .map_err(|error| download_error("IO_ERROR", error))?;
    let destination = root.join("versions").join(&version_id);
    match fs::symlink_metadata(&destination) {
        Ok(_) => return Err(download_error("CONFLICT", "目标版本目录已存在。")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(download_error("IO_ERROR", error)),
    }

    let instance_id = format!("local:{}", destination.display());
    let mut data = backend.data.lock().unwrap();
    let task_id = match data.tasks.iter().find(|task| {
        task.kind == kind
            && task.instance_id.as_deref() == Some(instance_id.as_str())
            && !matches!(task.status.as_str(), "succeeded" | "failed" | "cancelled")
    }) {
        Some(task) => task.id.clone(),
        None => {
            let id = generated_id("install-version");
            let now = download_timestamp();
            data.tasks.insert(
                0,
                TaskInfo {
                    id: id.clone(),
                    name: title,
                    kind: kind.into(),
                    instance_id: Some(instance_id.clone()),
                    status: "queued".into(),
                    phase: "waiting".into(),
                    created_at: now.clone(),
                    updated_at: now,
                    ..Default::default()
                },
            );
            data.touch(StateResource::Tasks);
            let worker_id = id.clone();
            let started = thread::Builder::new()
                .name("version-install".into())
                .spawn(move || {
                    run_install(&app, root, request, instance_id, worker_id);
                });
            if let Err(error) = started {
                data.tasks.retain(|task| task.id != id);
                return Err(download_error("INTERNAL_ERROR", error));
            }
            id
        }
    };
    Ok(SavedInfo::changed(
        "安装请求已提交。",
        vec![download_resource("tasks")],
        vec![task_id],
    ))
}

pub(super) fn minecraft_client() -> Result<reqwest::blocking::Client, ApiError> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(90))
        .user_agent(concat!("MCUGLauncher/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| download_error("NETWORK_ERROR", error))
}

pub(super) fn download_error(code: &str, message: impl std::fmt::Display) -> ApiError {
    ApiError {
        code: code.into(),
        message: message.to_string(),
        retryable: matches!(code, "NETWORK_ERROR" | "IO_ERROR" | "INTERNAL_ERROR"),
        field_errors: Default::default(),
    }
}

pub(super) fn download_timestamp() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
}

pub(super) fn download_resource(kind: &str) -> ResourceKeyInfo {
    ResourceKeyInfo {
        kind: kind.into(),
        instance_id: None,
    }
}

pub(super) fn report_install(
    backend: &Backend,
    task_id: &str,
    phase: &str,
    progress: Option<(u64, u64)>,
) -> io::Result<()> {
    loop {
        let mut data = backend.data.lock().unwrap();
        let task = data
            .tasks
            .iter_mut()
            .find(|task| task.id == task_id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::Interrupted, "任务已移除。"))?;
        match task.status.as_str() {
            "cancelling" => {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "安装已取消。"));
            }
            "paused" => {
                drop(data);
                thread::sleep(Duration::from_millis(100));
            }
            _ => {
                if task.status == "running"
                    && task.phase == phase
                    && progress.is_none()
                    && task.progress.is_none()
                {
                    return Ok(());
                }
                task.status = "running".into();
                task.phase = phase.into();
                task.progress = progress.map(|(completed, total)| TaskProgressInfo {
                    completed,
                    total: Some(total),
                    unit: "items".into(),
                });
                task.updated_at = download_timestamp();
                data.touch(StateResource::Tasks);
                return Ok(());
            }
        }
    }
}

pub(super) fn install_error(error: io::Error) -> ApiError {
    let code = match error.kind() {
        io::ErrorKind::NotFound => "NOT_FOUND",
        io::ErrorKind::AlreadyExists => "CONFLICT",
        _ if error
            .get_ref()
            .is_some_and(|source| source.is::<reqwest::Error>()) =>
        {
            "NETWORK_ERROR"
        }
        _ => "IO_ERROR",
    };
    download_error(code, error)
}

impl VersionInstall {
    pub(super) fn from_pack(
        dependencies: &std::collections::BTreeMap<String, String>,
    ) -> Result<Self, ApiError> {
        let invalid = |message: &str| ApiError::validation("无法安装整合包。", "path", message);
        let game = dependencies
            .get("minecraft")
            .filter(|id| safe_component(id))
            .ok_or_else(|| invalid("缺少有效的 Minecraft 版本。"))?;
        let mut loaders = dependencies
            .iter()
            .filter(|(key, _)| key.as_str() != "minecraft");
        let Some((loader, version)) = loaders.next() else {
            return Ok(Self::Vanilla {
                version: game.clone(),
                instance_name: None,
            });
        };
        let kind = Loader::parse(loader.trim_end_matches("-loader"))
            .ok_or_else(|| invalid("整合包要求的加载器暂不支持。"))?;
        if loaders.next().is_some() || !safe_component(version) || !kind.compatible(game, version) {
            return Err(invalid("整合包的加载器版本无效或与 Minecraft 版本不兼容。"));
        }
        Ok(Self::Modded {
            kind,
            minecraft_version: game.clone(),
            loader_version: version.clone(),
            instance_name: None,
        })
    }

    pub(super) fn profile(&self) -> String {
        match self {
            Self::Vanilla {
                version,
                instance_name,
            } => instance_name.clone().unwrap_or_else(|| version.clone()),
            Self::Modded {
                kind,
                minecraft_version,
                loader_version,
                instance_name,
            } => instance_name
                .clone()
                .unwrap_or_else(|| kind.profile_id(minecraft_version, loader_version)),
        }
    }

    pub(super) fn pack_details(&self) -> (&str, &'static str) {
        match self {
            Self::Vanilla { version, .. } => (version, "Vanilla"),
            Self::Modded {
                kind,
                minecraft_version,
                ..
            } => (minecraft_version, kind.name()),
        }
    }

    pub(super) fn run(
        &self,
        client: &reqwest::blocking::Client,
        root: &Path,
        backend: &Backend,
        report: &impl Fn(&str, Option<(u64, u64)>) -> io::Result<()>,
    ) -> io::Result<()> {
        match self {
            Self::Vanilla {
                version,
                instance_name,
            } => {
                let target = instance_name.as_deref().unwrap_or(version);
                download_vanilla_as(client, root, version, target, report)
            }
            Self::Modded {
                kind,
                minecraft_version,
                loader_version,
                instance_name,
            } => match kind {
                Loader::Meta(loader) => loader.install(
                    client,
                    root,
                    minecraft_version,
                    loader_version,
                    instance_name.as_deref(),
                    report,
                ),
                Loader::NeoForge | Loader::Forge => {
                    let java = backend.data.lock().unwrap().state.config.java.clone();
                    let managed = backend.config_dir().join("java-runtimes");
                    let install = match kind {
                        Loader::NeoForge => neoforge::install,
                        _ => forge::install,
                    };
                    install(
                        client,
                        root,
                        minecraft_version,
                        loader_version,
                        instance_name.as_deref(),
                        (&java, &managed),
                        report,
                    )
                }
            },
        }
    }
}

fn run_install(
    app: &AppHandle,
    root: PathBuf,
    request: VersionInstall,
    instance_id: String,
    task_id: String,
) {
    let backend = app.state::<Backend>();
    let result = minecraft_client().and_then(|client| {
        request
            .run(&client, &root, &backend, &|phase, progress| {
                report_install(&backend, &task_id, phase, progress)
            })
            .map_err(install_error)
    });

    let mut data = backend.data.lock().unwrap();
    let mut changed = Vec::new();
    if result.is_ok()
        && Path::new(data.state.config.root())
            .canonicalize()
            .ok()
            .as_ref()
            == Some(&root)
    {
        match local_instances::scan(&root) {
            Ok(catalog) => {
                let mut config = data.state.config.clone();
                config.retain_instance_selection(&catalog);
                if config.selected_instance_id != data.state.config.selected_instance_id
                    && let Err(error) = backend.write_config(&mut data, config)
                {
                    eprintln!("[mcugl] 无法清除已失效的实例选择：{}", error.message);
                }
                let previous_selection = data.state.selected_instance_id.clone();
                data.replace_instance_catalog(catalog);
                if previous_selection != data.state.selected_instance_id {
                    changed.push(TaskResourceKey {
                        kind: "overview".into(),
                        instance_id: None,
                    });
                }
                changed.push(TaskResourceKey {
                    kind: "instances".into(),
                    instance_id: None,
                });
            }
            Err(error) => eprintln!("[mcugl] 安装后扫描实例失败：{error}"),
        }
    }
    finish_install(&mut data, &task_id, instance_id, result, changed);
}

pub(super) fn finish_install(
    data: &mut crate::demo::Data,
    task_id: &str,
    instance_id: String,
    result: Result<(), ApiError>,
    changed: Vec<TaskResourceKey>,
) {
    let Some(task) = data.tasks.iter_mut().find(|task| task.id == task_id) else {
        return;
    };
    if task.status == "cancelling" {
        task.status = "cancelled".into();
    } else if let Err(error) = result {
        task.status = "failed".into();
        task.error = Some(TaskInfoError {
            code: error.code,
            message: error.message,
            retryable: error.retryable,
            field_errors: error.field_errors,
        });
    } else {
        task.status = "succeeded".into();
        task.result = Some(TaskResultInfo {
            changed,
            entity_ids: vec![instance_id],
        });
    }
    task.phase = task.status.clone();
    task.updated_at = download_timestamp();
    data.touch(StateResource::Tasks);
}

/// 返回尚未接入在线来源的加载器示例版本。
fn list_demo_loaders(minecraft_version: String, loader: String) -> LoaderListInfo {
    let versions = match loader.to_lowercase().as_str() {
        "quilt" => vec!["0.24.0", "0.23.2", "0.23.1"],
        "forge" => vec!["47.2.0", "47.1.3", "47.0.19"],
        _ => vec!["0.16.9", "0.16.8", "0.16.5", "0.15.11"],
    };
    LoaderListInfo {
        minecraft_version,
        loader,
        versions: versions.into_iter().map(String::from).collect(),
    }
}
