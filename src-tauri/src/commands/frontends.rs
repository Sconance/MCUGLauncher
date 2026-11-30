//! 前端包管理命令：导入、列出、切换、移除。
//!
//! 这些是宿主自己的管理接口，不属于对第三方前端公开的内核方法表
//! （`kernel_manifest.methods` 仍然只列 `frontend::` 能调用的 66 个方法）。

use std::path::Path;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::{
    frontends::{self, InstalledFrontend, PackageError},
    model::{ApiError, ResourceKeyInfo, SavedInfo},
    state::Backend,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrontendSummary {
    pub identifier: String,
    pub name: String,
    pub version: String,
    pub kernel_api: String,
    pub entry: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub homepage: Option<String>,
    /// 包内是否带图标；`true` 时界面可以调 `read_frontend_icon` 取图。
    pub has_icon: bool,
    /// 是否是当前选中的前端（多个版本时只有最新版本会被加载）。
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrontendList {
    /// 配置里选中的 identifier；`None` 表示官方前端。
    pub active: Option<String>,
    pub items: Vec<FrontendSummary>,
}

fn api_error(code: &str, message: impl Into<String>, retryable: bool) -> ApiError {
    ApiError {
        code: code.into(),
        message: message.into(),
        retryable,
        field_errors: Default::default(),
    }
}

fn map_error(error: PackageError) -> ApiError {
    let (code, retryable) = match &error {
        PackageError::Invalid(_) => ("VALIDATION_ERROR", false),
        PackageError::Conflict(_) => ("CONFLICT", false),
        PackageError::Io(_) => ("IO_ERROR", true),
    };
    api_error(code, error.message().to_string(), retryable)
}

fn summary(item: &InstalledFrontend, active: Option<&str>) -> FrontendSummary {
    FrontendSummary {
        identifier: item.identifier.clone(),
        name: item.name.clone(),
        version: item.version.clone(),
        kernel_api: item.kernel_api.clone(),
        entry: item.entry.clone(),
        author: item.author.clone(),
        description: item.description.clone(),
        homepage: item.homepage.clone(),
        has_icon: item.icon.is_some(),
        active: active == Some(item.identifier.as_str()),
    }
}

#[tauri::command]
pub fn list_frontends(backend: State<'_, Backend>) -> Result<FrontendList, ApiError> {
    let active = backend
        .data
        .lock()
        .map(|data| data.state.config.frontend.clone())
        .unwrap_or_default();
    let items = frontends::list(backend.config_dir())
        .map_err(|message| api_error("IO_ERROR", message, true))?;
    Ok(FrontendList {
        active: active.clone(),
        items: items
            .iter()
            .map(|item| summary(item, active.as_deref()))
            .collect(),
    })
}

/// 读取已安装前端的图标，返回 `data:` URL；没有图标时返回 `null`，界面回退到内置图标。
#[tauri::command]
pub fn read_frontend_icon(
    backend: State<'_, Backend>,
    identifier: String,
    version: Option<String>,
) -> Result<Option<String>, ApiError> {
    let items = frontends::list(backend.config_dir())
        .map_err(|message| api_error("IO_ERROR", message, true))?;
    let item = if let Some(version) = version {
        items
            .into_iter()
            .find(|item| item.identifier == identifier && item.version == version)
    } else {
        items
            .into_iter()
            .filter(|item| item.identifier == identifier)
            .max_by_key(|item| semver::Version::parse(&item.version).ok())
    };
    let Some(item) = item else {
        return Ok(None);
    };
    let Some(icon) = item.icon else {
        return Ok(None);
    };
    frontends::icon_data_url(&icon).map_err(|message| api_error("IO_ERROR", message, true))
}

#[tauri::command]
pub fn install_frontend(    backend: State<'_, Backend>,
    path: String,
) -> Result<FrontendSummary, ApiError> {
    if path.trim().is_empty() {
        return Err(api_error("VALIDATION_ERROR", "没有选择前端包。", false));
    }
    let installed = frontends::install(backend.config_dir(), Path::new(&path)).map_err(map_error)?;
    let active = backend
        .data
        .lock()
        .map(|data| data.state.config.frontend.clone())
        .unwrap_or_default();
    Ok(summary(&installed, active.as_deref()))
}

/// 切换当前前端；`identifier` 为 `null` 时切回官方前端。重启后生效。
#[tauri::command]
pub fn use_frontend(
    backend: State<'_, Backend>,
    identifier: Option<String>,
    expected_revision: u64,
) -> Result<SavedInfo, ApiError> {
    let mut data = backend.data.lock().unwrap();
    if let Some(identifier) = &identifier {
        frontends::resolve_active(backend.config_dir(), identifier).map_err(|message| {
            api_error(
                "VALIDATION_ERROR",
                format!("这个前端包无法加载：{message}"),
                false,
            )
        })?;
    }
    let mut config = data.state.config.clone();
    config.frontend = identifier;
    backend.save_config(&mut data, config, expected_revision)?;
    Ok(SavedInfo::changed(
        "前端包已切换，点「重启前端包」立即生效（或重启启动器）。",
        vec![ResourceKeyInfo {
            kind: "settings".into(),
            instance_id: None,
        }],
        Vec::new(),
    ))
}

/// 立即按当前配置重建界面，让新选中的前端生效。不退出进程。
#[tauri::command]
pub fn reload_frontend(app: AppHandle, backend: State<'_, Backend>) -> Result<SavedInfo, ApiError> {
    let config_dir = backend.config_dir().to_path_buf();
    let selected = backend
        .data
        .lock()
        .map(|data| data.state.config.frontend.clone())
        .map_err(|_| api_error("INTERNAL_ERROR", "状态锁已损坏。", false))?;
    let next = crate::resolve_selected_frontend(&config_dir, selected).map_err(|message| {
        api_error(
            "VALIDATION_ERROR",
            format!("这个前端包无法加载：{message}"),
            false,
        )
    })?;
    let label = next
        .as_ref()
        .map(|frontend| {
            format!(
                "{} {}",
                frontend.manifest.name, frontend.manifest.version
            )
        })
        .unwrap_or_else(|| "官方前端包".to_string());

    let handle = app;
    // 先让这次调用的响应回到页面，再重建窗口；否则页面会在拿到结果前被销毁，
    // 前端就只能看到一条「调用中断」，分不清是成功还是失败。
    //
    // 注意：必须在独立线程里建窗。`WebviewWindowBuilder::build()` 会把建窗请求
    // 投递到事件循环并阻塞等待结果；如果在主线程（事件循环）里调用就会死锁。
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        if let Err(error) = crate::switch_frontend(&handle, next) {
            crate::report_warning(
                &handle,
                "无法重启前端包",
                &format!("{error}\n\n可以关闭启动器后重新打开。"),
            );
        }
    });

    Ok(SavedInfo::changed(
        format!("正在重启前端包：{label}…"),
        Vec::new(),
        Vec::new(),
    ))
}

/// 移除已安装的前端包；`version` 为空时移除全部版本。
#[tauri::command]
pub fn remove_frontend(
    backend: State<'_, Backend>,
    identifier: String,
    version: Option<String>,
    expected_revision: u64,
) -> Result<SavedInfo, ApiError> {
    let removed = frontends::remove(backend.config_dir(), &identifier, version.as_deref())
        .map_err(map_error)?;
    if !removed {
        return Err(api_error(
            "NOT_FOUND",
            format!("前端包 {identifier} 不在已安装列表里。"),
            false,
        ));
    }
    let mut data = backend.data.lock().unwrap();
    let config = data.state.config.clone();
    let still_selected = config.frontend.as_deref() == Some(identifier.as_str());
    let any_left = frontends::list(backend.config_dir())
        .map(|items| items.iter().any(|item| item.identifier == identifier))
        .unwrap_or(false);
    if still_selected && !any_left {
        let mut config = config;
        config.frontend = None;
        backend.save_config(&mut data, config, expected_revision)?;
        return Ok(SavedInfo::changed(
            "前端包已移除，并切回官方前端包；点「重启前端包」立即生效。",
            vec![ResourceKeyInfo {
                kind: "settings".into(),
                instance_id: None,
            }],
            Vec::new(),
        ));
    }
    Ok(SavedInfo::changed("前端包已移除。", Vec::new(), Vec::new()))
}

/// 打开（或聚焦/关闭）「选择前端包」弹窗，供宿主快捷键 `Ctrl+/` 调用。
#[tauri::command]
pub fn open_frontend_switcher(app: AppHandle) {
    std::thread::spawn(move || {
        if let Err(error) = crate::open_frontend_switcher_window(&app) {
            eprintln!("[mcugl] 打开前端包选择窗口失败：{error}");
        }
    });
}

/// 关闭「选择前端包」弹窗。
#[tauri::command]
pub fn close_frontend_switcher(app: AppHandle) {
    crate::close_frontend_switcher_window(&app);
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EscapeShortcutConfig {
    pub enabled: bool,
    pub shortcut: String,
}

/// 读取窗口级「强制切回官方前端包」快捷键配置（默认关闭，默认键位 `Ctrl+Alt+C`）。
#[tauri::command]
pub fn get_escape_shortcut(backend: State<'_, Backend>) -> Result<EscapeShortcutConfig, ApiError> {
    let data = backend
        .data
        .lock()
        .map_err(|_| api_error("INTERNAL_ERROR", "状态锁已损坏。", false))?;
    Ok(EscapeShortcutConfig {
        enabled: data.state.config.escape_shortcut_enabled,
        shortcut: if data.state.config.escape_shortcut.trim().is_empty() {
            crate::launcher_config::DEFAULT_ESCAPE_SHORTCUT.into()
        } else {
            data.state.config.escape_shortcut.clone()
        },
    })
}

/// 更新窗口级「强制切回官方前端包」快捷键开关与键位，并即时同步到当前主窗口。
#[tauri::command]
pub fn set_escape_shortcut(
    app: AppHandle,
    backend: State<'_, Backend>,
    enabled: bool,
    shortcut: String,
) -> Result<EscapeShortcutConfig, ApiError> {
    let trimmed = shortcut.trim().to_string();
    if trimmed.is_empty() {
        return Err(api_error("VALIDATION_ERROR", "快捷键不能为空。", false));
    }
    {
        let mut data = backend
            .data
            .lock()
            .map_err(|_| api_error("INTERNAL_ERROR", "状态锁已损坏。", false))?;
        data.state.config.escape_shortcut_enabled = enabled;
        data.state.config.escape_shortcut = trimmed.clone();
        data.state
            .config
            .save(backend.config_dir())
            .map_err(|error| api_error("IO_ERROR", format!("保存配置失败：{error}"), true))?;
    }
    crate::sync_escape_shortcut_to_windows(&app, enabled, &trimmed);
    Ok(EscapeShortcutConfig {
        enabled,
        shortcut: trimmed,
    })
}

/// 窗口级快捷键触发强制切回官方前端包（仅在已开启且当前为第三方前端时生效）。
#[tauri::command]
pub fn trigger_escape_shortcut(app: AppHandle, backend: State<'_, Backend>) {
    let enabled = backend
        .data
        .lock()
        .map(|data| data.state.config.escape_shortcut_enabled)
        .unwrap_or(false);
    if enabled {
        crate::shortcut::trigger_force_official(app);
    }
}

/// 前端首屏渲染确认（清除重启自动回退标记）。
#[tauri::command]
pub fn confirm_frontend_boot(watchdog: State<'_, crate::watchdog::FrontendWatchdog>) {
    watchdog.confirm_boot();
}

/// 前端心跳上报（用于聚焦状态卡死检测）。
#[tauri::command]
pub fn frontend_heartbeat(watchdog: State<'_, crate::watchdog::FrontendWatchdog>) {
    watchdog.heartbeat();
}
