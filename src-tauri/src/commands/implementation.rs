//! Tauri 命令层：前端唯一的后端入口。
//!
//! 约定：
//! - 命令名使用 snake_case，前端通过 `invoke("命令名", { camelCase 参数 })` 调用；
//! - 命令返回语义化结果，失败通过 `Err(ApiError)` 抛出；
//! - 状态变更由前端在命令返回后重新调用查询命令获取，事件仅作为可选的推送优化。

#![allow(unused_variables)]

use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, State};
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    DEVICE_OS,
    demo::{StateResource, avatar_for},
    launcher_config::LauncherConfig,
    local_instances,
    model::*,
    state::Backend,
};

pub const EVENT_TASKS: &str = "launcher://tasks";
pub const EVENT_COMMUNITY: &str = "launcher://community";
pub const EVENT_AVATAR: &str = "launcher://avatar";
/// 设置资源发生变化时推送。
///
/// **当前前端没有监听任何 `launcher://` 事件**：它靠窗口聚焦时的
/// `refreshState()` 同步（`src/state/launcher.tsx`）。这些 emit 是为将来的
/// 事件驱动刷新预留的，目前发出但无人消费——不要据此假设界面会自动更新。
pub const EVENT_SETTINGS_CHANGED: &str = "launcher://settings";

fn emit<T: Serialize + Clone>(app: &AppHandle, event: &str, payload: T) {
    let _ = app.emit(event, payload);
}

pub(super) fn generated_id(prefix: &str) -> String {
    let value = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("{prefix}-{value}")
}

// ---------------------------------------------------------------- 状态

/// 返回只包含全局选择的概览资源。
#[tauri::command]
pub fn get_overview(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    data.resource_snapshot(
        data.revisions.overview,
        LauncherOverview {
            app_version: data.state.app_version.clone(),
            selected_instance_id: data.state.selected_instance_id.clone(),
            active_account_id: data.state.active_account_id.clone(),
        },
    )
}

/// 返回全局设置资源。
#[tauri::command]
pub fn get_settings(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    let state = &data.state;
    let config = &state.config;
    let active_sources = if config.data_source_mode == "custom" {
        &config.custom_data_sources
    } else {
        &state.default_data_sources
    };
    data.resource_snapshot(
        data.revisions.settings,
        SettingsInfo {
            root: config.root().into(),
            game_roots: config.game_roots.clone(),
            java: config.java.clone(),
            width: config.width as i64,
            height: config.height as i64,
            ram: config.ram as i64,
            auto_memory: config.auto_memory,
            anonymous: config.anonymous,
            has_community_key: state.has_community_key,
            has_admin_key: state.has_admin_key,
            skin_station: state.skin_station.clone(),
            cape: state.cape.clone(),
            data_sources: active_sources.clone(),
            default_data_sources: state.default_data_sources.clone(),
            custom_data_sources: config.custom_data_sources.clone(),
            data_source_mode: config.data_source_mode.clone(),
            auto_chinese: config.auto_chinese,
        },
    )
}

#[tauri::command]
pub fn list_accounts(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    data.resource_snapshot(data.revisions.accounts, data.state.accounts.clone())
}

#[tauri::command]
pub fn list_instances(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    data.resource_snapshot(
        data.revisions.instances,
        InstanceCatalogInfo {
            items: data.state.instances.clone(),
            version_groups: data.state.version_groups.clone(),
        },
    )
}

/// 扫描所有已登记游戏目录，并合并其本地实例。
#[tauri::command]
pub fn list_all_instances(backend: State<'_, Backend>) -> Result<InstanceCatalogInfo, ApiError> {
    let roots = backend.data.lock().unwrap().state.config.game_roots.clone();
    let mut combined = InstanceCatalogInfo {
        items: Vec::new(),
        version_groups: Vec::new(),
    };
    let mut groups = std::collections::BTreeMap::<String, Vec<VersionChoice>>::new();

    for root in roots {
        let path = Path::new(&root);
        let catalog = local_instances::scan(path).map_err(|error| game_root_error(path, error))?;
        combined.items.extend(catalog.items);
        for group in catalog.version_groups {
            groups.entry(group.label).or_default().extend(group.versions);
        }
    }

    combined.items.sort_by(|left, right| left.id.cmp(&right.id));
    combined.version_groups = groups
        .into_iter()
        .map(|(label, mut versions)| {
            versions.sort_by(|left, right| left.name.cmp(&right.name));
            VersionGroupInfo {
                label,
                count: versions.len() as u64,
                versions,
            }
        })
        .collect();
    Ok(combined)
}

/// 从已登记列表移除游戏目录，不会删除目录中的文件。
#[tauri::command]
pub fn remove_game_root(
    backend: State<'_, Backend>,
    root: String,
    expected_revision: u64,
) -> Result<SavedInfo, ApiError> {
    let mut data = backend.data.lock().unwrap();
    data.ensure_settings_revision(expected_revision)?;
    let mut config = data.state.config.clone();
    if !config.game_roots.iter().any(|entry| entry == &root) {
        return Err(ApiError {
            code: "NOT_FOUND".into(),
            message: "游戏目录不在已登记列表中。".into(),
            retryable: false,
            field_errors: HashMap::new(),
        });
    }
    config.remove_root(&root);
    let active_root_removed = data.state.config.root() == root;
    let catalog = if active_root_removed {
        let next_root = config.root().to_owned();
        Some(if next_root.is_empty() {
            local_instances::scan(Path::new("")).map_err(|error| game_root_error(Path::new(""), error))?
        } else {
            select_game_root(&mut config, next_root)?
        })
    } else {
        None
    };
    backend.save_config(&mut data, config, expected_revision)?;
    if let Some(catalog) = catalog {
        data.replace_instance_catalog(catalog);
    }
    let mut changed = vec![ResourceKeyInfo {
        kind: "settings".into(),
        instance_id: None,
    }];
    if active_root_removed {
        changed.extend(["instances", "overview", "instanceMods"].map(|kind| ResourceKeyInfo {
            kind: kind.into(),
            instance_id: None,
        }));
    }
    Ok(SavedInfo::changed("游戏目录已移除。", changed, vec![root]))
}

#[tauri::command]
pub fn list_servers(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    data.resource_snapshot(data.revisions.servers, data.state.servers.clone())
}

#[tauri::command]
pub fn list_bookmarks(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    data.resource_snapshot(data.revisions.bookmarks, data.state.favorites.clone())
}

/// 切换当前游戏目录中的实例。
#[tauri::command]
pub fn select_instance(
    app: AppHandle,
    backend: State<'_, Backend>,
    instance_id: String,
) -> Result<SavedInfo, ApiError> {
    let state = {
        let mut data = backend.data.lock().unwrap();
        if !data
            .state
            .instances
            .iter()
            .any(|item| item.id == instance_id)
        {
            return Err(ApiError {
                code: "NOT_FOUND".into(),
                message: "实例不存在。".into(),
                retryable: false,
                field_errors: HashMap::new(),
            });
        }
        data.state.selected_instance_id = Some(instance_id.clone());
        data.mutating_snapshot(&[StateResource::Overview])
    };
    drop(state);
    Ok(SavedInfo::changed(
        "当前实例已切换。",
        vec![
            ResourceKeyInfo {
                kind: "overview".into(),
                instance_id: None,
            },
            ResourceKeyInfo {
                kind: "instanceMods".into(),
                instance_id: Some(instance_id),
            },
        ],
        Vec::new(),
    ))
}

// ---------------------------------------------------------------- 启动

// `launch_to_server` 已移到 `commands::launch`，与 `launch_game` 共用启动编排。

// ---------------------------------------------------------------- 服务器

/// 按稳定 ID 新增或更新服务器收藏。
#[tauri::command]
pub fn save_server(
    app: AppHandle,
    backend: State<'_, Backend>,
    name: String,
    address: String,
    id: Option<String>,
    instance_id: Option<String>,
) -> Result<SavedInfo, ApiError> {
    let mut message = "服务器已添加。".to_string();
    let state = {
        let mut data = backend.data.lock().unwrap();
        if let Some(id) = id.filter(|value| !value.is_empty()) {
            if let Some(server) = data.state.servers.iter_mut().find(|item| item.id == id) {
                server.name = name.clone();
                server.address = address.clone();
                server.instance_id = instance_id.clone();
                message = "服务器已更新。".to_string();
            } else {
                return Err(ApiError {
                    code: "NOT_FOUND".into(),
                    message: "服务器收藏不存在。".into(),
                    retryable: false,
                    field_errors: HashMap::new(),
                });
            }
        } else if data
            .state
            .servers
            .iter()
            .any(|item| item.address == address)
        {
            return Err(ApiError {
                code: "CONFLICT".into(),
                message: "这个地址已经在收藏里了。".into(),
                retryable: false,
                field_errors: HashMap::new(),
            });
        } else {
            data.state.servers.push(SavedServerInfo {
                id: generated_id("server"),
                name,
                address,
                instance_id,
            });
        }
        data.mutating_snapshot(&[StateResource::Servers])
    };
    drop(state);
    Ok(SavedInfo::changed(
        message,
        vec![ResourceKeyInfo {
            kind: "servers".into(),
            instance_id: None,
        }],
        Vec::new(),
    ))
}

/// 删除服务器收藏。
#[tauri::command]
pub fn delete_server(
    app: AppHandle,
    backend: State<'_, Backend>,
    id: String,
) -> Result<SavedInfo, ApiError> {
    let state = {
        let mut data = backend.data.lock().unwrap();
        let before = data.state.servers.len();
        data.state.servers.retain(|item| item.id != id);
        if data.state.servers.len() == before {
            return Err(ApiError {
                code: "NOT_FOUND".into(),
                message: "服务器收藏不存在。".into(),
                retryable: false,
                field_errors: HashMap::new(),
            });
        }
        data.mutating_snapshot(&[StateResource::Servers])
    };
    drop(state);
    Ok(SavedInfo::changed(
        "服务器已删除。",
        vec![ResourceKeyInfo {
            kind: "servers".into(),
            instance_id: None,
        }],
        vec![id],
    ))
}

/// 查询服务器在线状态与延迟。
///
/// 走 `core::server_ping` 的 Server List Ping 协议。服务器不可达不算命令失败——
/// 列表需要显示"离线 + 原因"，所以网络层失败会落到 `ServerPingInfo::online = false`；
/// 只有地址写法不合法（空主机名、端口越界、IPv6 缺方括号）才返回 `VALIDATION_ERROR`。
///
/// 会阻塞到超时（默认 8 秒），因此走 `spawn_blocking`：首页会并发查询多个
/// 服务器，同步命令会把 Tauri 的 IPC 线程串行占住。
#[tauri::command]
pub async fn ping_server(address: String) -> Result<ServerPingInfo, ApiError> {
    let query = address.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let report = crate::core::server_ping::ping_default(&query).map_err(|message| {
            ApiError::validation(message, "address", "服务器地址格式不正确。")
        })?;
        Ok(ServerPingInfo {
            id: query,
            online: report.online,
            players: report.players,
            max: report.max,
            ping: report.ping,
            motd: report.motd,
            version: report.version,
            error: report.error,
        })
    })
    .await
    .map_err(|error| ApiError {
        code: "INTERNAL_ERROR".into(),
        message: format!("服务器探测失败：{error}"),
        retryable: true,
        field_errors: HashMap::new(),
    })?
}

// ---------------------------------------------------------------- 账号

/// 读取当前账号头像。
#[tauri::command]
pub fn read_avatar(backend: State<'_, Backend>) -> AvatarInfo {
    backend.data.lock().unwrap().avatar_for_current()
}

/// 创建登录会话；演示后端未连接认证服务。
#[tauri::command]
#[allow(unused_variables)]
pub fn start_login(
    provider: String,
    account: Option<String>,
    password: Option<String>,
) -> Result<LoginSessionInfo, ApiError> {
    Err(ApiError::unsupported("start_login"))
}

/// 按稳定 ID 切换当前账号。
#[tauri::command]
pub fn select_account(
    app: AppHandle,
    backend: State<'_, Backend>,
    account_id: String,
) -> Result<SavedInfo, ApiError> {
    let (state, avatar) = {
        let mut data = backend.data.lock().unwrap();
        let account = data.select_account(&account_id)?;
        let avatar = avatar_for(&account.player, &account.kind);
        data.avatar = avatar.clone();
        (
            data.mutating_snapshot(&[StateResource::Overview, StateResource::Accounts]),
            avatar,
        )
    };
    drop(state);
    emit(&app, EVENT_AVATAR, avatar);
    Ok(SavedInfo::changed(
        "当前账号已切换。",
        vec![
            ResourceKeyInfo {
                kind: "overview".into(),
                instance_id: None,
            },
            ResourceKeyInfo {
                kind: "accounts".into(),
                instance_id: None,
            },
        ],
        vec![account_id],
    ))
}

/// 按稳定 ID 移除本机保存的账号。
#[tauri::command]
pub fn forget_account(
    app: AppHandle,
    backend: State<'_, Backend>,
    account_id: String,
) -> Result<SavedInfo, ApiError> {
    let (state, avatar) = {
        let mut data = backend.data.lock().unwrap();
        let fallback = data.forget_account(&account_id)?;
        let avatar = avatar_for(&fallback.player, &fallback.kind);
        data.avatar = avatar.clone();
        (
            data.mutating_snapshot(&[StateResource::Overview, StateResource::Accounts]),
            avatar,
        )
    };
    drop(state);
    emit(&app, EVENT_AVATAR, avatar);
    Ok(SavedInfo::changed(
        "账号已从本机移除。",
        vec![
            ResourceKeyInfo {
                kind: "overview".into(),
                instance_id: None,
            },
            ResourceKeyInfo {
                kind: "accounts".into(),
                instance_id: None,
            },
        ],
        vec![account_id],
    ))
}

/// 设置或清除离线皮肤；空 `path` 表示清除。
///
/// 只对离线账号生效：正版与 MUA 的皮肤来自认证站，不能在这里覆盖。
/// 设置时会校验文件确实是 PNG 且尺寸合法（64 的整数倍），并把它复制到
/// 数据目录，避免用户之后移动/删除原文件导致皮肤失效。
///
/// 返回值是更新后的头像信息，前端可以直接替换头像，不必再调 `read_avatar`。
#[tauri::command]
pub fn set_offline_skin(
    app: AppHandle,
    backend: State<'_, Backend>,
    path: String,
) -> Result<AvatarInfo, ApiError> {
    let trimmed = path.trim().to_string();
    let data_dir = backend.config_dir().to_path_buf();

    if trimmed.is_empty() {
        let avatar = {
            let mut data = backend.data.lock().unwrap();
            let config = data.state.config.clone();
            let mut next = config;
            next.offline_skin = None;
            let expected = data.revisions.settings;
            backend.save_config(&mut data, next, expected)?;
            let avatar = data.avatar_for_current();
            data.touch(StateResource::Accounts);
            avatar
        };
        emit(&app, EVENT_AVATAR, avatar.clone());
        return Ok(avatar);
    }

    let source = Path::new(&trimmed).to_path_buf();
    if !source.is_file() {
        return Err(ApiError::validation(
            format!("找不到皮肤文件：{}", source.display()),
            "path",
            "请选择存在的 PNG 文件。",
        ));
    }
    let bytes = std::fs::read(&source).map_err(|error| ApiError {
        code: "IO_ERROR".into(),
        message: format!("无法读取皮肤文件：{error}"),
        retryable: false,
        field_errors: HashMap::new(),
    })?;
    validate_skin_png(&bytes)?;

    // 复制到数据目录：用户移动原文件后皮肤仍然有效。
    let directory = data_dir.join("skins");
    std::fs::create_dir_all(&directory).map_err(|error| ApiError {
        code: "IO_ERROR".into(),
        message: format!("无法创建皮肤目录：{error}"),
        retryable: true,
        field_errors: HashMap::new(),
    })?;
    let destination = directory.join("offline-skin.png");

    // 先落盘到临时文件、再 rename 覆盖：`fs::write` 直接覆盖会在中途失败时
    // 留下半个文件，把上一张皮肤毁掉。`rename` 在同一分区上是原子的。
    let staging = directory.join(format!("offline-skin-{}.png.tmp", std::process::id()));
    std::fs::write(&staging, &bytes).map_err(|error| ApiError {
        code: "IO_ERROR".into(),
        message: format!("无法保存皮肤：{error}"),
        retryable: true,
        field_errors: HashMap::new(),
    })?;
    if let Err(error) = std::fs::rename(&staging, &destination) {
        let _ = std::fs::remove_file(&staging);
        return Err(ApiError {
            code: "IO_ERROR".into(),
            message: format!("无法保存皮肤：{error}"),
            retryable: true,
            field_errors: HashMap::new(),
        });
    }

    let avatar = {
        let mut data = backend.data.lock().unwrap();
        let config = data.state.config.clone();
        let mut next = config;
        next.offline_skin = Some(destination.to_string_lossy().into_owned());
        let expected = data.revisions.settings;
        backend.save_config(&mut data, next, expected)?;
        let avatar = data.avatar_for_current();
        data.touch(StateResource::Accounts);
        avatar
    };
    emit(&app, EVENT_AVATAR, avatar.clone());
    Ok(avatar)
}

/// 校验皮肤 PNG：签名、IHDR 尺寸与体积上限。
///
/// 尺寸规则与 `PngSkinReader` 一致：边长是 64 的整数倍，且高等于边长
/// 或边长的一半（64×64 / 64×32 两种经典布局）。
fn validate_skin_png(bytes: &[u8]) -> Result<(), ApiError> {
    const MAX_BYTES: usize = 2 * 1024 * 1024;
    let invalid = |message: &str| {
        ApiError::validation(message.to_string(), "path", "皮肤必须是合法的 PNG 文件。")
    };

    if bytes.len() < 33 {
        return Err(invalid("文件太小，不是完整的 PNG。"));
    }
    if bytes.len() > MAX_BYTES {
        return Err(invalid("皮肤文件不能超过 2 MB。"));
    }
    if bytes[..8] != [137, 80, 78, 71, 13, 10, 26, 10] {
        return Err(invalid("文件头不是 PNG 签名。"));
    }
    if &bytes[12..16] != b"IHDR" {
        return Err(invalid("PNG 缺少 IHDR 块。"));
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width < 64 || width > 1024 || width % 64 != 0 {
        return Err(invalid("皮肤宽度必须是 64 的整数倍（最大 1024）。"));
    }
    // `height` 来自文件头，是完全不可信的值：直接写 `height * 2` 在 debug
    // 构建下会因 u32 溢出 panic。用 checked_mul 把它变成一次普通比较。
    if height != width && height.checked_mul(2) != Some(width) {
        return Err(invalid("皮肤高度必须是宽度本身或宽度的一半。"));
    }
    Ok(())
}

/// 查询登录会话。
#[tauri::command]
#[allow(unused_variables)]
pub fn get_login_session(auth_session_id: String) -> Result<LoginSessionInfo, ApiError> {
    Err(ApiError::unsupported("get_login_session"))
}

/// 为登录会话选择角色。
#[tauri::command]
#[allow(unused_variables)]
pub fn select_login_profile(
    auth_session_id: String,
    profile_id: String,
) -> Result<LoginSessionInfo, ApiError> {
    Err(ApiError::unsupported("select_login_profile"))
}

/// 取消登录会话。
#[tauri::command]
#[allow(unused_variables)]
pub fn cancel_login(auth_session_id: String) -> Result<LoginSessionInfo, ApiError> {
    Err(ApiError::unsupported("cancel_login"))
}

// ---------------------------------------------------------------- 设置

fn select_game_root(config: &mut LauncherConfig, path: String) -> Result<InstanceCatalogInfo, ApiError> {
    let root = Path::new(&path);
    let saved_root = config
        .game_roots
        .iter()
        .find(|entry| Path::new(entry) == root);
    let path = if let Some(saved_root) = saved_root {
        saved_root.clone()
    } else {
        if !root.is_absolute() || !root.is_dir() {
            return Err(ApiError::validation(
                "无法添加游戏目录。",
                "root",
                "请输入一个已存在的游戏根目录绝对路径。",
            ));
        }
        let canonical = root.canonicalize().map_err(|error| game_root_error(root, error))?;
        config
            .game_roots
            .iter()
            .find(|entry| {
                Path::new(entry)
                    .canonicalize()
                    .is_ok_and(|entry| entry == canonical)
            })
            .cloned()
            .unwrap_or(path)
    };
    let root = Path::new(&path);
    let catalog = local_instances::scan(root).map_err(|error| game_root_error(root, error))?;
    config.select_root(path);
    Ok(catalog)
}

fn game_root_error(root: &Path, error: std::io::Error) -> ApiError {
    ApiError {
        code: "IO_ERROR".into(),
        message: format!("无法读取游戏目录（{}）：{error}", root.display()),
        retryable: true,
        field_errors: HashMap::new(),
    }
}

/// 校验并持久化启动设置补丁。
#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    backend: State<'_, Backend>,
    patch: AppSettingsPatch,
    expected_revision: u64,
) -> Result<SavedInfo, ApiError> {
    if let Some(ram) = patch.ram {
        if !(512..=65536).contains(&ram) {
            return Err(ApiError::validation(
                "设置校验失败。",
                "ram",
                "内存必须在 512–65536 MB 之间。",
            ));
        }
    }
    if let Some(width) = patch.width {
        if !(640..=7680).contains(&width) {
            return Err(ApiError::validation(
                "设置校验失败。",
                "width",
                "窗口宽度必须在 640–7680 之间。",
            ));
        }
    }
    if let Some(height) = patch.height {
        if !(480..=4320).contains(&height) {
            return Err(ApiError::validation(
                "设置校验失败。",
                "height",
                "窗口高度必须在 480–4320 之间。",
            ));
        }
    }
    let mut changed = vec![ResourceKeyInfo {
        kind: "settings".into(),
        instance_id: None,
    }];
    let account_id = {
        let mut data = backend.data.lock().unwrap();
        data.ensure_settings_revision(expected_revision)?;
        let mut config = data.state.config.clone();
        let catalog = patch
            .root
            .filter(|value| !value.is_empty())
            .map(|root| select_game_root(&mut config, root))
            .transpose()?;
        if let Some(java) = patch.java {
            config.java = java;
        }
        if let Some(ram) = patch.ram {
            config.ram = ram as i32;
        }
        if let Some(width) = patch.width {
            config.width = width as i32;
        }
        if let Some(height) = patch.height {
            config.height = height as i32;
        }
        if let Some(value) = patch.auto_memory {
            config.auto_memory = value;
        }
        if let Some(value) = patch.auto_chinese {
            config.auto_chinese = value;
        }
        if let Some(value) = patch.anonymous {
            config.anonymous = value;
        }
        backend.save_config(&mut data, config, expected_revision)?;
        if let Some(catalog) = catalog {
            data.replace_instance_catalog(catalog);
            changed.extend(["instances", "overview"].map(|kind| ResourceKeyInfo {
                kind: kind.into(),
                instance_id: None,
            }));
            changed.push(ResourceKeyInfo {
                kind: "instanceMods".into(),
                instance_id: data.state.selected_instance_id.clone(),
            });
        }
        let state = &mut data.state;
        let account_id = patch.player.filter(|value| !value.is_empty()).and_then(|player| {
            let account = state.accounts.iter_mut().find(|account| {
                state.active_account_id.as_deref() == Some(account.id.as_str())
                    && account.kind == "offline"
                    && account.player != player
            })?;
            account.player = player;
            Some(account.id.clone())
        });
        if account_id.is_some() {
            data.touch(StateResource::Accounts);
        }
        account_id
    };
    if account_id.is_some() {
        changed.extend(["accounts", "avatar"].map(|kind| ResourceKeyInfo {
            kind: kind.into(),
            instance_id: None,
        }));
    }
    Ok(SavedInfo::changed(
        "设置已保存。",
        changed,
        account_id.into_iter().collect(),
    ))
}

/// 保存自定义数据源地址，可同时启用。
#[tauri::command]
pub fn save_custom_sources(
    app: AppHandle,
    backend: State<'_, Backend>,
    sources: DataSourceSet,
    expected_revision: u64,
    activate: Option<bool>,
) -> Result<SavedInfo, ApiError> {
    let activate = activate.unwrap_or(false);
    {
        let mut data = backend.data.lock().unwrap();
        let mut config = data.state.config.clone();
        config.custom_data_sources = sources;
        if activate {
            config.data_source_mode = "custom".into();
        }
        backend.save_config(&mut data, config, expected_revision)?;
    }
    Ok(SavedInfo::changed(
        if activate {
            "已保存并切换到自定义数据源。"
        } else {
            "已保存自定义数据源。"
        },
        vec![ResourceKeyInfo {
            kind: "settings".into(),
            instance_id: None,
        }],
        Vec::new(),
    ))
}

/// 切换默认或自定义数据源。
#[tauri::command]
pub fn use_data_sources(
    app: AppHandle,
    backend: State<'_, Backend>,
    mode: String,
    expected_revision: u64,
) -> Result<SavedInfo, ApiError> {
    if !matches!(mode.as_str(), "default" | "custom") {
        return Err(ApiError::validation("切换数据源失败。", "mode", "未知的数据源模式。"));
    }
    {
        let mut data = backend.data.lock().unwrap();
        let mut config = data.state.config.clone();
        config.data_source_mode = mode.clone();
        backend.save_config(&mut data, config, expected_revision)?;
    }
    let message = if mode == "custom" {
        "已切换为自定义数据源。"
    } else {
        "已恢复默认数据源。"
    };
    Ok(SavedInfo::changed(
        message,
        vec![ResourceKeyInfo {
            kind: "settings".into(),
            instance_id: None,
        }],
        Vec::new(),
    ))
}

/// 测试数据源地址是否可访问。
///
/// 探测语义是「现在能不能拿到」，不解析正文——公告是 Markdown、其余是 JSON，
/// 格式由各自的读取路径负责。`https` 走项目统一的 `reqwest` 客户端（需要 TLS），
/// `http` 走 `core::data_source_probe` 的纯 std 实现。
///
/// 探测失败不是命令失败：`TestResultInfo::ok = false` 并带原因，
/// 设置页把它显示成「失败 · 原因 · 耗时」。只有地址写法不合法才返回
/// `VALIDATION_ERROR`。
#[tauri::command]
pub async fn test_data_source(name: String, url: String) -> Result<TestResultInfo, ApiError> {
    use crate::core::data_source_probe;

    // 地址解析不触网，先同步校验，格式错就不用起线程。
    let target = data_source_probe::parse_url(&url)
        .map_err(|message| ApiError::validation(message, "url", "数据源地址格式不正确。"))?;

    // 探测最长 10 秒，且 https 分支会构造 `reqwest::blocking::Client`——
    // 它不能在 Tokio 运行时线程上创建/阻塞，必须放进 `spawn_blocking`。
    let probe_url = url.clone();
    let report = tauri::async_runtime::spawn_blocking(move || {
        use std::time::Instant;
        let started = Instant::now();
        if target.secure {
            let client = match reqwest::blocking::Client::builder()
                .timeout(data_source_probe::DEFAULT_TIMEOUT)
                .user_agent(concat!("MCUGLauncher/", env!("CARGO_PKG_VERSION")))
                .build()
            {
                Ok(client) => client,
                Err(error) => {
                    return data_source_probe::report_https(
                        None,
                        Some(&format!("无法创建网络客户端：{error}")),
                        started,
                    );
                }
            };
            match client.head(&probe_url).send() {
                Ok(response) => data_source_probe::report_https(
                    Some(response.status().as_u16()),
                    None,
                    started,
                ),
                Err(error) => {
                    data_source_probe::report_https(None, Some(&error.to_string()), started)
                }
            }
        } else {
            data_source_probe::probe_plain(&target, data_source_probe::DEFAULT_TIMEOUT, started)
        }
    })
    .await
    .map_err(|error| ApiError {
        code: "INTERNAL_ERROR".into(),
        message: format!("数据源探测失败：{error}"),
        retryable: true,
        field_errors: HashMap::new(),
    })?;

    Ok(TestResultInfo {
        name,
        url,
        ok: report.ok,
        message: report.message,
        ms: report.ms,
    })
}

/// 恢复默认窗口尺寸。
///
/// **只动启动器窗口，不碰 `config.width/height`。** 那两个字段是**游戏**分辨率
/// （`commands::launch` 把它们映射成 `resolution_width/height`），
/// 重置启动器窗口时改写它们会把用户的游戏分辨率一起改掉。
///
/// 启动器窗口的默认尺寸是 `lib.rs` 建窗时硬编码的，这里与之保持一致。
#[tauri::command]
pub fn reset_window(app: AppHandle) -> Result<SavedInfo, ApiError> {
    apply_window_size(&app, DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT);
    Ok(SavedInfo::changed(
        &format!("窗口尺寸已恢复默认（{DEFAULT_WINDOW_WIDTH}×{DEFAULT_WINDOW_HEIGHT}）。"),
        Vec::new(),
        Vec::new(),
    ))
}

/// 启动器主窗口的默认尺寸，与 `lib.rs` 建窗时的 `inner_size` 保持一致。
const DEFAULT_WINDOW_WIDTH: i32 = 1000;

const DEFAULT_WINDOW_HEIGHT: i32 = 600;

/// 把尺寸写回主窗口。窗口不存在（例如已关闭）时静默跳过——
/// 尺寸已经存进配置，下次启动会生效。
fn apply_window_size(app: &AppHandle, width: i32, height: i32) {
    use tauri::Manager;

    // 主窗口 label 形如 `main-<generation>-<index>`，取第一个匹配的即可。
    let Some(window) = app
        .webview_windows()
        .into_iter()
        .find(|(label, _)| label.starts_with(crate::MAIN_LABEL))
        .map(|(_, window)| window)
    else {
        return;
    };
    // 先取消最大化，否则 set_size 在最大化窗口上没有可见效果。
    if window.is_maximized().unwrap_or(false) {
        let _ = window.unmaximize();
    }
    let _ = window.set_size(tauri::LogicalSize::new(width as f64, height as f64));
    let _ = window.center();
}

/// 打开指定目录（root / config / saves / version / mods / screenshots）。
///
/// 目录不存在时先创建再打开——「打开存档文件夹」在没有存档时也应该给出
/// 一个可用目录，而不是报错。`kind` 不认识时回退到游戏根目录，
/// 与旧 Avalonia 版的行为一致。
#[tauri::command]
pub fn open_folder(
    app: AppHandle,
    backend: State<'_, Backend>,
    kind: String,
) -> Result<SavedInfo, ApiError> {
    use tauri_plugin_opener::OpenerExt;

    let (root, instance_dir) = {
        let data = backend.data.lock().unwrap();
        let root = data.state.config.root().to_owned();
        // 实例的 `id` 形如 `local:<绝对路径>`，直接取后半段，
        // 不要自己拼 `root/versions/<name>`——`name` 是显示名，用户改过之后
        // 就和目录名不一致了。`launch_game` 也是这么解析的。
        let instance_dir = data
            .state
            .selected_instance_id
            .as_deref()
            .and_then(|id| id.strip_prefix("local:"))
            .map(PathBuf::from);
        (root, instance_dir)
    };
    let config_dir = backend.config_dir().to_path_buf();

    // 实例级目录只有 `version` 需要真实实例。`mods` / `saves` / `screenshots`
    // 都在**游戏根目录**下，不在实例目录里——`core::game_launch` 把
    // `game_directory` 设成 `options.root`，`core::instance_mods::game_dir`
    // 也是从 `versions/<name>` 反推出 root。拼成 `instance/mods` 会指向一个
    // 永远为空的目录。
    let needs_instance = kind == "version";
    let Some(instance_dir) = instance_dir.or_else(|| {
        if needs_instance {
            None
        } else {
            Some(Path::new(&root).to_path_buf())
        }
    }) else {
        return Err(ApiError {
            code: "NOT_FOUND".into(),
            message: "还没有选择实例，请先在启动页选择一个实例。".into(),
            retryable: false,
            field_errors: HashMap::new(),
        });
    };

    // 游戏根目录为空时必须在拼接之前拦住。
    // `Path::new("").join("mods")` 得到的是相对路径 `"mods"`（不是空串），
    // 于是下面的 `create_dir_all` 会在**进程当前工作目录**下建出 `mods` /
    // `saves`，把文件系统搞乱。所以这里判的是 `root`，不是拼出来的 `path`。
    if root.trim().is_empty() && matches!(kind.as_str(), "root" | "mods" | "saves" | "screenshots") {
        return Err(ApiError {
            code: "VALIDATION_ERROR".into(),
            message: "还没有设置游戏目录，请先在设置里选择。".into(),
            retryable: false,
            field_errors: HashMap::new(),
        });
    }

    let path = match kind.as_str() {
        // 这三个是游戏根目录下的共享目录。
        "mods" => Path::new(&root).join("mods"),
        "saves" => Path::new(&root).join("saves"),
        "screenshots" => Path::new(&root).join("screenshots"),
        // 版本目录才是实例自己的。
        "version" => instance_dir,
        "config" => config_dir,
        _ => Path::new(&root).to_path_buf(),
    };

    // 兜底：任何情况下都不要拿相对路径去 create_dir_all。
    if !path.is_absolute() {
        return Err(ApiError {
            code: "VALIDATION_ERROR".into(),
            message: format!(
                "目标目录不是绝对路径（{}），请先在设置里选择游戏目录。",
                path.display()
            ),
            retryable: false,
            field_errors: HashMap::new(),
        });
    }

    // 目录不存在就建出来：打开一个空文件夹比报错有用。
    if let Err(error) = std::fs::create_dir_all(&path) {
        return Err(ApiError {
            code: "IO_ERROR".into(),
            message: format!("无法创建目录 {}：{error}", path.display()),
            retryable: true,
            field_errors: HashMap::new(),
        });
    }

    app.opener()
        .open_path(path.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|error| ApiError {
            code: "IO_ERROR".into(),
            message: format!("无法打开 {}：{error}", path.display()),
            retryable: true,
            field_errors: HashMap::new(),
        })?;

    Ok(SavedInfo::changed(
        &format!("已打开 {}", path.display()),
        Vec::new(),
        Vec::new(),
    ))
}

/// 读取启动器运行日志。
#[tauri::command]
pub fn read_log(backend: State<'_, Backend>) -> String {
    backend.data.lock().unwrap().log.clone()
}

/// 读取运行环境信息。
#[tauri::command]
pub fn get_system_info(backend: State<'_, Backend>) -> SystemInfoInfo {
    let root = backend.data.lock().unwrap().state.config.root().to_owned();
    SystemInfoInfo {
        app: "0.22.3".into(),
        dotnet: ".NET 8.0.11".into(),
        webview: "WebView2 130.0.2849.68".into(),
        os: DEVICE_OS.into(),
        root,
        data: backend.config_dir().to_string_lossy().into_owned(),
    }
}

/// 校验社区身份或管理员密钥。
///
/// 与旧 Avalonia 版保持同一套语义：
/// - 密钥格式先做本地校验（至少 8 个字符），不合格直接判负；
/// - `admin`：本机还没有管理员密钥时，本次输入即成为密钥；已有密钥时必须完全一致；
/// - `community`：直接记录为社区身份密钥（社区身份不参与鉴权，只用于署名）。
///
/// 密钥本身落在 `LauncherConfig` 里（`mcuglauncher.conf.json`），
/// `has_community_key` / `has_admin_key` 随之更新，设置页据此显示"已设置"。
#[tauri::command]
pub fn verify_key(
    app: AppHandle,
    backend: State<'_, Backend>,
    role: String,
    key: String,
) -> Result<KeyResultInfo, ApiError> {
    let trimmed = key.trim();
    if trimmed.chars().count() < 8 {
        return Ok(KeyResultInfo {
            role,
            ok: false,
            message: "密钥格式不正确，请向群管理员确认。".into(),
        });
    }
    // 只接受两个已知角色。之前用 `if role == "admin" { … } else { … }`，
    // 于是 "Admin"、"adm"、"" 都会静默写进 community_key 并报成功。
    if !matches!(role.as_str(), "admin" | "community") {
        return Ok(KeyResultInfo {
            role,
            ok: false,
            message: "未知的密钥类型。".into(),
        });
    }

    let (result, saved) = {
        let mut data = backend.data.lock().unwrap();
        let config = data.state.config.clone();
        // 这里的 `expected` 只是让 `save_config` 走同一条落盘路径；真正的并发
        // 保护在命令签名之外——`verify_key` 是用户主动点按钮触发的单次写入，
        // 前端没有 revision 可以带。因此在锁内读取当前 revision，
        // 保证读-改-写整体在同一个临界区里完成，不会被别的写入插进来。
        let expected = data.revisions.settings;

        if role == "admin" {
            match config.admin_key.as_deref().filter(|key| !key.is_empty()) {
                // 还没有密钥：本次输入即成为密钥。
                None => {
                    let mut next = config;
                    next.admin_key = Some(trimmed.to_string());
                    backend.save_config(&mut data, next, expected)?;
                    (
                        KeyResultInfo {
                            role,
                            ok: true,
                            message: "已设置本机管理员密钥。".into(),
                        },
                        true,
                    )
                }
                Some(existing) if existing == trimmed => (
                    KeyResultInfo {
                        role,
                        ok: true,
                        message: "验证成功".into(),
                    },
                    false,
                ),
                Some(_) => (
                    KeyResultInfo {
                        role,
                        ok: false,
                        message: "管理员密钥不匹配。".into(),
                    },
                    false,
                ),
            }
        } else {
            let mut next = config;
            next.community_key = Some(trimmed.to_string());
            backend.save_config(&mut data, next, expected)?;
            (
                KeyResultInfo {
                    role,
                    ok: true,
                    message: "验证成功".into(),
                },
                true,
            )
        }
    };

    if saved {
        // 一次加锁完成「读配置 → 同步 has_* 标志 → 递增 revision」，
        // 避免两次加锁之间被别的写入插进来导致标志与配置不一致。
        {
            let mut data = backend.data.lock().unwrap();
            let has_community = data
                .state
                .config
                .community_key
                .as_deref()
                .is_some_and(|key| !key.is_empty());
            let has_admin = data
                .state
                .config
                .admin_key
                .as_deref()
                .is_some_and(|key| !key.is_empty());
            data.state.has_community_key = has_community;
            data.state.has_admin_key = has_admin;
            data.touch(StateResource::Settings);
        }
        emit(
            &app,
            EVENT_SETTINGS_CHANGED,
            SavedInfo::changed(
                "密钥已保存。",
                vec![ResourceKeyInfo {
                    kind: "settings".into(),
                    instance_id: None,
                }],
                Vec::new(),
            ),
        );
    }

    Ok(result)
}
// ---------------------------------------------------------------- 存档

/// 列出本机存档备份。
#[tauri::command]
pub fn list_save_backups(backend: State<'_, Backend>) -> Vec<SaveBackupInfo> {
    backend.data.lock().unwrap().backups.clone()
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

// ---------------------------------------------------------------- 任务与游戏

/// 列出任务队列与当前进度。
#[tauri::command]
pub fn list_tasks(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    let tasks: Vec<TaskInfo> = data
        .tasks
        .iter()
        .cloned()
        .map(|mut task| {
            task.allowed_actions = task.actions();
            task
        })
        .collect();
    data.resource_snapshot(data.revisions.tasks, tasks)
}

/// 对任务执行暂停/继续/取消/删除。
#[tauri::command]
pub fn task_action(
    app: AppHandle,
    backend: State<'_, Backend>,
    id: String,
    action: String,
) -> Result<SavedInfo, ApiError> {
    let tasks = {
        let mut data = backend.data.lock().unwrap();
        let task = data
            .tasks
            .iter_mut()
            .find(|task| task.id == id)
            .ok_or_else(|| ApiError {
                code: "NOT_FOUND".into(),
                message: "任务不存在。".into(),
                retryable: false,
                field_errors: HashMap::new(),
            })?;
        task.apply_action(&action)?;
        task.updated_at = OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .unwrap_or_default();
        if action == "delete" {
            data.tasks.retain(|task| task.id != id);
        }
        data.touch(StateResource::Tasks);
        data.tasks.clone()
    };
    emit(&app, EVENT_TASKS, tasks);
    Ok(SavedInfo::changed(
        "任务操作已接受。",
        vec![ResourceKeyInfo {
            kind: "tasks".into(),
            instance_id: None,
        }],
        vec![id],
    ))
}

/// 列出由本次启动器启动、仍在运行的游戏。
#[tauri::command]
pub fn list_game_sessions(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    data.resource_snapshot(data.revisions.game_sessions, data.games.clone())
}

// ---------------------------------------------------------------- 内容

/// 搜索尚未接入在线来源的内置演示项目。
pub(super) fn search_demo_content(
    backend: State<'_, Backend>,
    category: String,
    query: String,
    game: Option<String>,
    loader: Option<String>,
) -> ContentSearchResult {
    let keyword = query.to_lowercase();
    let items = backend
        .data
        .lock()
        .unwrap()
        .content
        .iter()
        .filter(|item| {
            keyword.is_empty()
                || item.name.to_lowercase().contains(&keyword)
                || item.description.to_lowercase().contains(&keyword)
                || item
                    .tags
                    .iter()
                    .any(|tag| tag.to_lowercase().contains(&keyword))
        })
        .filter(|item| category.is_empty() || item.category == category)
        .filter(|item| match game.as_deref() {
            Some(game) if !game.is_empty() => item.game_versions.iter().any(|entry| entry == game),
            _ => true,
        })
        .filter(|item| match loader.as_deref() {
            Some(loader) if !loader.is_empty() => item.loaders.iter().any(|entry| entry == loader),
            _ => true,
        })
        .cloned()
        .collect();
    ContentSearchResult {
        category,
        request_id: "req-1".into(),
        items,
    }
}

/// 返回内置演示项目的示例版本。
pub(super) fn list_demo_content_versions(
    backend: State<'_, Backend>,
    id: String,
    request_id: Option<String>,
    game: Option<String>,
    loader: Option<String>,
) -> ResourceVersionsInfo {
    let name = backend
        .data
        .lock()
        .unwrap()
        .content
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.name.clone())
        .unwrap_or_else(|| id.clone());
    let target_game = game.as_deref().unwrap_or_default().trim();
    let target_loader = loader.as_deref().unwrap_or_default().trim().to_ascii_lowercase();
    let sample = [
        ("1.21.4", "fabric", "release"),
        ("1.21.4", "neoforge", "release"),
        ("1.21.4", "neoforge", "beta"),
        ("1.21.1", "fabric", "release"),
        ("1.20.1", "forge", "release"),
    ];
    let versions = sample
        .into_iter()
        .enumerate()
        .filter(|(_, (mc, ld, _))| {
            (target_game.is_empty() || *mc == target_game)
                && (target_loader.is_empty() || *ld == target_loader)
        })
        .map(|(index, (version, ld, vtype))| ResourceVersionInfo {
            id: format!("{id}-{index}"),
            name: format!("{name} {version} ({ld})"),
            files: vec![format!("{id}-{version}-{ld}.jar")],
            game_versions: vec![version.into()],
            loaders: vec![ld.into()],
            version_type: vtype.into(),
        })
        .collect();
    ResourceVersionsInfo {
        request_id: request_id.unwrap_or_else(|| id.clone()),
        token: format!("token-{id}"),
        game: if target_game.is_empty() {
            "不限游戏版本".into()
        } else {
            target_game.into()
        },
        loader: if target_loader.is_empty() {
            "不限加载器".into()
        } else {
            target_loader
        },
        items: versions,
    }
}

/// 收藏或取消收藏资源项目。
#[tauri::command]
pub fn toggle_bookmark(
    app: AppHandle,
    backend: State<'_, Backend>,
    id: String,
    name: String,
    description: String,
    kind: String,
    #[allow(unused_variables)] author: Option<String>,
) -> SavedInfo {
    let state = {
        let mut data = backend.data.lock().unwrap();
        let exists = data.state.favorites.iter().any(|item| item.id == id);
        if exists {
            data.state.favorites.retain(|item| item.id != id);
        } else {
            data.state.favorites.push(FavoriteInfo {
                id: id.clone(),
                kind,
                name: name.clone(),
                description,
            });
        }
        data.mutating_snapshot(&[StateResource::Bookmarks])
    };
    let _ = &state;
    if state.favorites.iter().any(|item| item.name == name) {
        SavedInfo::changed(
            format!("已收藏 {name}。"),
            vec![ResourceKeyInfo {
                kind: "bookmarks".into(),
                instance_id: None,
            }],
            vec![id],
        )
    } else {
        SavedInfo::changed(
            format!("已取消收藏 {name}。"),
            vec![ResourceKeyInfo {
                kind: "bookmarks".into(),
                instance_id: None,
            }],
            vec![id],
        )
    }
}

/// 返回尚未接入在线来源的加载器示例版本。
pub(super) fn list_demo_loaders(minecraft_version: String, loader: String) -> LoaderListInfo {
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

// ---------------------------------------------------------------- 实例维护

/// 生成绑定实例修订号且十分钟有效的卸载计划。
#[tauri::command]
pub fn preview_uninstall(
    backend: State<'_, Backend>,
    instance_id: String,
) -> Result<UninstallPreviewInfo, ApiError> {
    backend
        .data
        .lock()
        .unwrap()
        .create_uninstall_plan(&instance_id, Duration::minutes(10))
}

/// 校验卸载计划；演示后端不执行文件删除。
#[tauri::command]
pub fn apply_uninstall(
    backend: State<'_, Backend>,
    plan_id: String,
) -> Result<SavedInfo, ApiError> {
    let data = backend.data.lock().unwrap();
    data.validate_plan(&plan_id, "uninstall", data.revisions.instances)?;
    Err(ApiError::unsupported("apply_uninstall"))
}

/// 克隆实例，可选择包含存档与服务器列表。
#[tauri::command]
#[allow(unused_variables)]
pub fn clone_instance(
    instance_id: String,
    display_name: String,
    #[allow(unused_variables)] saves: Option<bool>,
    #[allow(unused_variables)] servers: Option<bool>,
) -> Result<SavedInfo, ApiError> {
    Err(ApiError::unsupported("clone_instance"))
}

/// 将实例导出为整合包 ZIP。
#[tauri::command]
#[allow(unused_variables)]
pub fn export_instance(
    instance_id: String,
    path: String,
    #[allow(unused_variables)] servers: Option<bool>,
    #[allow(unused_variables)] saves: Option<bool>,
) -> Result<SavedInfo, ApiError> {
    Err(ApiError::unsupported("export_instance"))
}

/// 检查实例中由启动器管理的内容更新。
#[tauri::command]
#[allow(unused_variables)]
pub fn check_updates(
    backend: State<'_, Backend>,
    instance_id: String,
) -> Result<ContentUpdatesInfo, ApiError> {
    Err(ApiError::unsupported("check_updates"))
}

/// 为所选项目生成更新预览。
#[tauri::command]
#[allow(unused_variables)]
pub fn preview_updates(
    backend: State<'_, Backend>,
    check_id: String,
    #[allow(unused_variables)] projects: Option<Vec<String>>,
) -> Result<ContentUpdatePreviewInfo, ApiError> {
    Err(ApiError::unsupported("preview_updates"))
}

/// 按预览结果把更新加入队列。
#[tauri::command]
#[allow(unused_variables)]
pub fn apply_updates(plan_id: String) -> Result<SavedInfo, ApiError> {
    Err(ApiError::unsupported("apply_updates"))
}

/// 读取实例启动设置与继承状态。
#[tauri::command]
pub fn read_launch_options(
    backend: State<'_, Backend>,
    instance_id: String,
    request_id: Option<String>,
) -> LaunchOptionsInfo {
    let data = backend.data.lock().unwrap();
    let config = &data.state.config;
    LaunchOptionsInfo {
        request_id: request_id.unwrap_or_else(|| instance_id.clone()),
        token: format!("launch-{instance_id}"),
        instance_id: instance_id.clone(),
        display_name: instance_id,
        inherited: false,
        settings: LaunchSettings {
            auto_memory: config.auto_memory,
            full_screen: false,
            ram_mb: config.ram as i64,
            width: config.width as i64,
            height: config.height as i64,
            java: config.java.clone(),
            jvm_arguments: String::new(),
            window_title: "MCUG Launcher".into(),
            server: String::new(),
            auto_chinese: config.auto_chinese,
        },
    }
}

/// 保存实例启动设置。
#[tauri::command]
#[allow(unused_variables)]
pub fn save_launch_options(
    app: AppHandle,
    backend: State<'_, Backend>,
    token: String,
    #[allow(unused_variables)] instance_id: String,
    #[allow(unused_variables)] display_name: String,
    settings: LaunchSettings,
    #[allow(unused_variables)] inherit: Option<bool>,
) -> Result<SavedInfo, ApiError> {
    Err(ApiError::unsupported("save_launch_options"))
}

// ---------------------------------------------------------------- 社区

/// 读取社区公告、推荐与语录。
#[tauri::command]
pub fn get_community(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    data.resource_snapshot(data.revisions.community, data.community.clone())
}

/// 重新拉取社区内容。
#[tauri::command]
pub fn refresh_community(backend: State<'_, Backend>) -> ResourceSnapshot {
    get_community(backend)
}

/// 覆写本机推荐列表。
#[tauri::command]
pub fn save_recommendations(
    app: AppHandle,
    backend: State<'_, Backend>,
    items: Vec<RecommendationInfo>,
) -> SavedInfo {
    let community = {
        let mut data = backend.data.lock().unwrap();
        data.community.recommendations = items;
        data.touch(StateResource::Community);
        data.community.clone()
    };
    emit(&app, EVENT_COMMUNITY, community);
    SavedInfo::changed(
        "本地内容已更新。",
        vec![ResourceKeyInfo {
            kind: "community".into(),
            instance_id: None,
        }],
        Vec::new(),
    )
}

#[cfg(test)]
mod tests {
    use super::validate_skin_png;
    use std::path::Path;

    /// 游戏根目录为空时，`Path::new("").join("mods")` 得到的是**相对路径**
    /// `"mods"` 而不是空串，`is_empty()` 返回 false。如果只判拼接结果的
    /// 空串，`create_dir_all` 就会在进程当前工作目录下建出 `mods`。
    /// 因此必须判 `root` 本身，并且对结果再加一道绝对路径兜底。
    #[test]
    fn joining_an_empty_root_yields_a_relative_path() {
        let joined = Path::new("").join("mods");
        assert_eq!(joined, Path::new("mods"));
        assert!(!joined.as_os_str().is_empty(), "拼接结果不是空串");
        assert!(!joined.is_absolute(), "但它是相对路径——必须被拦住");
    }

    /// 正常配置下三个共享目录都是绝对路径，能通过兜底检查。
    #[test]
    fn shared_directories_are_absolute_when_root_is_set() {
        let root = if cfg!(windows) { r"C:\games\.minecraft" } else { "/games/.minecraft" };
        for name in ["mods", "saves", "screenshots"] {
            let path = Path::new(root).join(name);
            assert!(path.is_absolute(), "{} 应当是绝对路径", path.display());
        }
    }

    /// 造一个只有 PNG 签名与 IHDR 的字节串，足够过尺寸校验。
    fn fake_png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![137, 80, 78, 71, 13, 10, 26, 10];
        bytes.extend_from_slice(&13u32.to_be_bytes()); // IHDR 长度
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]); // bit depth / color type / …
        bytes.extend_from_slice(&[0, 0, 0, 0]); // 假 CRC
        bytes
    }

    #[test]
    fn accepts_standard_skin_sizes() {
        assert!(validate_skin_png(&fake_png(64, 64)).is_ok());
        assert!(validate_skin_png(&fake_png(64, 32)).is_ok());
        assert!(validate_skin_png(&fake_png(128, 128)).is_ok());
        assert!(validate_skin_png(&fake_png(1024, 1024)).is_ok());
    }

    #[test]
    fn rejects_a_file_that_is_not_png() {
        assert!(validate_skin_png(b"not a png at all, but long enough to read").is_err());
        assert!(validate_skin_png(&[]).is_err());
    }

    #[test]
    fn rejects_sizes_that_are_not_multiples_of_64() {
        assert!(validate_skin_png(&fake_png(63, 63)).is_err());
        assert!(validate_skin_png(&fake_png(100, 100)).is_err());
        assert!(validate_skin_png(&fake_png(2048, 2048)).is_err());
    }

    #[test]
    fn rejects_a_height_that_is_neither_width_nor_half_of_it() {
        // 64×48 不是合法的皮肤布局。
        assert!(validate_skin_png(&fake_png(64, 48)).is_err());
        assert!(validate_skin_png(&fake_png(64, 64 + 64)).is_err());
    }

    /// `height` 来自文件头，完全不可信。`height * 2` 在 debug 构建下会因
    /// u32 溢出 panic，必须走 checked_mul。
    #[test]
    fn survives_an_absurd_height_without_overflowing() {
        assert!(validate_skin_png(&fake_png(64, u32::MAX)).is_err());
        assert!(validate_skin_png(&fake_png(64, u32::MAX / 2 + 1)).is_err());
        assert!(validate_skin_png(&fake_png(64, 0)).is_err());
    }
}
