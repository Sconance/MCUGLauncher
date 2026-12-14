//! 设置、系统诊断、数据源和密钥命令。
//!
//! 设置写入必须携带 `expectedRevision`，由后端负责并发冲突校验。

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager, State};

#[allow(unused_imports)]
pub use super::launch::scan_java;
use super::{EVENT_SETTINGS_CHANGED, emit};
use crate::{
    DEVICE_OS,
    launcher_config::LauncherConfig,
    local_instances,
    model::{
        ApiError, AppSettingsPatch, DataSourceSet, InstanceCatalogInfo, KeyResultInfo,
        ResourceKeyInfo, SavedInfo, SystemInfoInfo, TestResultInfo,
    },
    runtime::StateResource,
    state::Backend,
};

/// 启动器主窗口的默认尺寸，与 `lib.rs` 建窗时的 `inner_size` 保持一致。
const DEFAULT_WINDOW_WIDTH: i32 = 1000;
const DEFAULT_WINDOW_HEIGHT: i32 = 600;

fn select_game_root(
    config: &mut LauncherConfig,
    path: String,
) -> Result<InstanceCatalogInfo, ApiError> {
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
        let canonical = root
            .canonicalize()
            .map_err(|error| game_root_error(root, error))?;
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
    config.retain_instance_selection(&catalog);
    Ok(catalog)
}

pub(super) fn game_root_error(root: &Path, error: std::io::Error) -> ApiError {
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
    #[allow(unused_variables)] app: AppHandle,
    backend: State<'_, Backend>,
    patch: AppSettingsPatch,
    expected_revision: u64,
) -> Result<SavedInfo, ApiError> {
    let _change = backend.begin_file_change()?;
    if let Some(ram) = patch.ram
        && !(512..=65536).contains(&ram)
    {
        return Err(ApiError::validation(
            "设置校验失败。",
            "ram",
            "内存必须在 512–65536 MB 之间。",
        ));
    }
    if let Some(width) = patch.width
        && !(640..=7680).contains(&width)
    {
        return Err(ApiError::validation(
            "设置校验失败。",
            "width",
            "窗口宽度必须在 640–7680 之间。",
        ));
    }
    if let Some(height) = patch.height
        && !(480..=4320).contains(&height)
    {
        return Err(ApiError::validation(
            "设置校验失败。",
            "height",
            "窗口高度必须在 480–4320 之间。",
        ));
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
        let account_id = patch
            .player
            .filter(|value| !value.is_empty())
            .and_then(|player| {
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

/// 从已登记列表移除游戏目录，不会删除目录中的文件。
#[tauri::command]
pub fn remove_game_root(
    backend: State<'_, Backend>,
    root: String,
    expected_revision: u64,
) -> Result<SavedInfo, ApiError> {
    let _change = backend.begin_file_change()?;
    remove_registered_root(&backend, root, expected_revision)
}

fn remove_registered_root(
    backend: &Backend,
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
        config.selected_instance_id = None;
        let next_root = config.root().to_owned();
        Some(if next_root.is_empty() {
            local_instances::scan(Path::new(""))
                .map_err(|error| game_root_error(Path::new(""), error))?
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
        changed.extend(
            ["instances", "overview", "instanceMods"].map(|kind| ResourceKeyInfo {
                kind: kind.into(),
                instance_id: None,
            }),
        );
    }
    Ok(SavedInfo::changed("游戏目录已移除。", changed, vec![root]))
}

/// 保存自定义数据源地址，可同时启用。
#[tauri::command]
pub fn save_custom_sources(
    #[allow(unused_variables)] app: AppHandle,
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
    #[allow(unused_variables)] app: AppHandle,
    backend: State<'_, Backend>,
    mode: String,
    expected_revision: u64,
) -> Result<SavedInfo, ApiError> {
    if !matches!(mode.as_str(), "default" | "custom") {
        return Err(ApiError::validation(
            "切换数据源失败。",
            "mode",
            "未知的数据源模式。",
        ));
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
/// `http://` 与 `https://` 统一交给 `core::data_source_probe` 探测，不解析正文。
/// 探测失败落到 `TestResultInfo::ok = false`；仅地址格式非法时返回 `VALIDATION_ERROR`。
#[tauri::command]
pub async fn test_data_source(name: String, url: String) -> Result<TestResultInfo, ApiError> {
    use crate::core::data_source_probe;

    // 地址解析不触网，先同步校验，格式错就不用起阻塞任务。
    data_source_probe::parse_url(&url)
        .map_err(|message| ApiError::validation(message, "url", "数据源地址格式不正确。"))?;

    let probe_url = url.clone();
    let report = tauri::async_runtime::spawn_blocking(move || data_source_probe::probe(&probe_url))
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
/// 若找不到主窗口或任意窗口操作失败，则返回明确的 `ApiError` 而不是假装成功。
#[tauri::command]
pub fn reset_window(app: AppHandle) -> Result<SavedInfo, ApiError> {
    apply_window_size(&app, DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)?;
    Ok(SavedInfo::changed(
        format!("窗口尺寸已恢复默认（{DEFAULT_WINDOW_WIDTH}×{DEFAULT_WINDOW_HEIGHT}）。"),
        Vec::new(),
        Vec::new(),
    ))
}

fn apply_window_size(app: &AppHandle, width: i32, height: i32) -> Result<(), ApiError> {
    // 主窗口 label 形如 `main-<generation>-<index>`，取第一个匹配的即可。
    let Some(window) = app
        .webview_windows()
        .into_iter()
        .find(|(label, _)| label.starts_with(crate::MAIN_LABEL))
        .map(|(_, window)| window)
    else {
        return Err(missing_main_window_error());
    };
    // 先取消最大化，否则 set_size 在最大化窗口上没有可见效果。
    if window
        .is_maximized()
        .map_err(|error| window_operation_error("读取窗口最大化状态失败", error))?
    {
        window
            .unmaximize()
            .map_err(|error| window_operation_error("取消窗口最大化失败", error))?;
    }
    window
        .set_size(tauri::LogicalSize::new(width as f64, height as f64))
        .map_err(|error| window_operation_error("调整窗口尺寸失败", error))?;
    window
        .center()
        .map_err(|error| window_operation_error("居中窗口失败", error))?;
    Ok(())
}

fn missing_main_window_error() -> ApiError {
    ApiError {
        code: "NOT_FOUND".into(),
        message: "未找到启动器主窗口，无法重置窗口尺寸。".into(),
        retryable: true,
        field_errors: HashMap::new(),
    }
}

fn window_operation_error(action: &str, error: impl std::fmt::Display) -> ApiError {
    ApiError {
        code: "INTERNAL_ERROR".into(),
        message: format!("{action}：{error}"),
        retryable: true,
        field_errors: HashMap::new(),
    }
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
    if root.trim().is_empty() && matches!(kind.as_str(), "root" | "mods" | "saves" | "screenshots")
    {
        return Err(ApiError {
            code: "VALIDATION_ERROR".into(),
            message: "还没有设置游戏目录，请先在设置里选择。".into(),
            retryable: false,
            field_errors: HashMap::new(),
        });
    }

    let game_dir = crate::core::game_launch::resolve_game_dir(Path::new(&root), &instance_dir);
    let path = match kind.as_str() {
        // 隔离实例打开实例自身目录，非隔离实例打开游戏根目录下的共享目录。
        "mods" => game_dir.join("mods"),
        "saves" => game_dir.join("saves"),
        "screenshots" => game_dir.join("screenshots"),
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
        format!("已打开 {}", path.display()),
        Vec::new(),
        Vec::new(),
    ))
}

/// 读取启动器运行日志。
#[tauri::command]
pub fn read_log(backend: State<'_, Backend>) -> String {
    backend.data.lock().unwrap().read_log()
}

/// 读取运行环境信息。
#[tauri::command]
pub fn get_system_info(app: AppHandle, backend: State<'_, Backend>) -> SystemInfoInfo {
    let root = backend.data.lock().unwrap().state.config.root().to_owned();
    SystemInfoInfo {
        app: app.package_info().version.to_string(),
        dotnet: String::new(),
        webview: tauri::webview_version().unwrap_or_default(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_active_root_clears_instance_selection_on_disk() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("game");
        let instance = root.join("versions").join("test");
        std::fs::create_dir_all(&instance).unwrap();
        std::fs::write(instance.join("test.json"), br#"{"id":"test"}"#).unwrap();
        let directory = temp.path().join("config");
        let backend = Backend::open(directory.clone(), || Ok(root.clone())).unwrap();
        let revision = {
            let mut data = backend.data.lock().unwrap();
            let instance_id = data.state.instances[0].id.clone();
            backend.select_instance(&mut data, &instance_id).unwrap();
            data.revisions.settings
        };

        remove_registered_root(&backend, root.to_str().unwrap().into(), revision).unwrap();
        assert_eq!(
            backend.data.lock().unwrap().state.selected_instance_id,
            None
        );
        let config =
            LauncherConfig::load_or_create(&directory, || panic!("existing config")).unwrap();
        assert_eq!(config.selected_instance_id, None);
        assert!(config.game_roots.is_empty());
        assert!(instance.is_dir());
    }

    #[test]
    fn window_reset_errors_report_clear_codes_and_retryability() {
        let missing = missing_main_window_error();
        assert_eq!(missing.code, "NOT_FOUND");
        assert!(missing.retryable);
        assert!(missing.message.contains("主窗口"));

        let op = window_operation_error("调整窗口尺寸失败", "platform error");
        assert_eq!(op.code, "INTERNAL_ERROR");
        assert!(op.retryable);
        assert!(op.message.contains("调整窗口尺寸失败"));
        assert!(op.message.contains("platform error"));
    }
}
