//! 账号、头像和登录会话命令。
//!
//! 登录状态是判别式会话；访问令牌不得通过 DTO 返回到前端。

use std::{collections::HashMap, path::Path, sync::Arc};
use tauri::{AppHandle, Manager, State};

use super::{EVENT_AVATAR, emit, generated_id};
use crate::{
    core::avatar::{self, SkinSaveError},
    core::external_auth::session::ExternalSession,
    core::microsoft::{self, Session},
    core::skin_export,
    model::{ApiError, AvatarInfo, LoginSessionInfo, ResourceKeyInfo, SavedInfo},
    runtime::StateResource,
    state::Backend,
};

/// 读取当前或指定账号头像。
///
/// 磁盘读取、微软正版皮肤拉取与 base64 编码均在后台线程与 `backend.data` 锁外执行并走缓存；
/// `refresh = Some(true)` 时强制绕过缓存重新从 Mojang 拉取。
#[tauri::command]
pub async fn read_avatar(
    app: AppHandle,
    account_id: Option<String>,
    refresh: Option<bool>,
) -> AvatarInfo {
    let handle = app.clone();
    let force_refresh = refresh.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        handle
            .state::<Backend>()
            .resolve_avatar(account_id.as_deref(), force_refresh)
    })
    .await
    .unwrap_or_else(|_| avatar::fallback_avatar("", "offline"))
}

/// 查询指定账号或当前账号的披风。
#[tauri::command]
pub async fn read_cape(
    app: AppHandle,
    account_id: Option<String>,
    refresh: Option<bool>,
) -> Result<Option<String>, ApiError> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Backend>()
            .resolve_cape(account_id.as_deref(), refresh.unwrap_or(false))
    })
    .await
    .map_err(|_| internal_error("读取披风的后台任务意外结束。"))?
}

/// 将 PNG 皮肤导出到用户指定的文件。
#[tauri::command]
pub async fn export_skin(
    app: AppHandle,
    path: std::path::PathBuf,
    data_url: String,
) -> Result<String, ApiError> {
    let config_dir = app.state::<Backend>().config_dir().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        skin_export::export(&path, &data_url, &config_dir)
    })
    .await
    .map_err(|_| internal_error("导出皮肤的后台任务意外结束。"))?
    .map_err(|error| match error {
        skin_export::Error::Data(message) => {
            ApiError::validation("皮肤数据无效。", "dataUrl", message)
        }
        skin_export::Error::Path(message) => {
            ApiError::validation("导出路径无效。", "path", message)
        }
        skin_export::Error::Io(error) => ApiError {
            code: "IO_ERROR".into(),
            message: format!("无法导出皮肤：{error}"),
            retryable: true,
            field_errors: Default::default(),
        },
    })?;
    Ok("皮肤已导出。".into())
}

/// 创建设备码会话并启动后台授权轮询。
#[tauri::command]
pub async fn start_login(
    app: AppHandle,
    provider: String,
    account: Option<String>,
    password: Option<String>,
) -> Result<LoginSessionInfo, ApiError> {
    if provider != "microsoft" {
        return Err(ApiError::unsupported("start_login"));
    }
    drop((account, password));
    tauri::async_runtime::spawn_blocking(move || {
        let client = microsoft::client().map_err(|error| ApiError::from(&error))?;
        let code =
            microsoft::request_device_code(&client).map_err(|error| ApiError::from(&error))?;
        let id = generated_id("auth");
        let session = Arc::new(Session::new(&code));
        let initial = session_info(&id, session.status());
        let worker = session.clone();
        let backend = app.state::<Backend>();
        {
            let mut sessions = backend.login_sessions.lock().unwrap();
            sessions.retain(|_, session| session.retain());
            sessions.insert(id.clone(), LoginSession::Microsoft(session));
        }
        let worker_app = app.clone();
        if std::thread::Builder::new()
            .name("mcugl-microsoft-login".into())
            .spawn(move || {
                worker.run(&client, &code, |login| {
                    let backend = worker_app.state::<Backend>();
                    let id = login.account.id.clone();
                    backend.credentials.with_account(&id, || {
                        worker.complete(|| backend.save_microsoft_account(login))
                    });
                });
            })
            .is_err()
        {
            backend.login_sessions.lock().unwrap().remove(&id);
            return Err(internal_error("无法启动微软登录后台任务。"));
        }
        Ok(initial)
    })
    .await
    .map_err(|_| internal_error("微软登录后台任务意外结束。"))?
}

/// 按稳定 ID 切换当前账号。
#[tauri::command]
pub fn select_account(
    app: AppHandle,
    backend: State<'_, Backend>,
    account_id: String,
) -> Result<SavedInfo, ApiError> {
    {
        let mut data = backend.data.lock().unwrap();
        backend.select_account(&mut data, &account_id)?;
    }
    let avatar_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let avatar = avatar_app.state::<Backend>().resolve_current_avatar();
        emit(&avatar_app, EVENT_AVATAR, avatar);
    });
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

/// 创建本机离线账号。
#[tauri::command]
pub fn add_offline_account(
    backend: State<'_, Backend>,
    player: String,
) -> Result<SavedInfo, ApiError> {
    let mut data = backend.data.lock().unwrap();
    let id = backend.add_offline_account(&mut data, &player)?;
    Ok(SavedInfo::changed(
        "离线账号已创建。",
        vec![ResourceKeyInfo {
            kind: "accounts".into(),
            instance_id: None,
        }],
        vec![id],
    ))
}

/// 按稳定 ID 移除本机保存的账号。
#[tauri::command]
pub fn forget_account(
    app: AppHandle,
    backend: State<'_, Backend>,
    account_id: String,
) -> Result<SavedInfo, ApiError> {
    backend.credentials.with_account(&account_id, || {
        let mut data = backend.data.lock().unwrap();
        backend.forget_account(&mut data, &account_id)
    })?;
    let avatar_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let avatar = avatar_app.state::<Backend>().resolve_current_avatar();
        emit(&avatar_app, EVENT_AVATAR, avatar);
    });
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
    let trimmed = path.trim();
    let data_dir = backend.config_dir().to_path_buf();

    if trimmed.is_empty() {
        {
            let mut data = backend.data.lock().unwrap();
            let mut next = data.state.config.clone();
            next.offline_skin = None;
            let expected = data.revisions.settings;
            backend.save_config(&mut data, next, expected)?;
            data.touch(StateResource::Accounts);
        }
        backend.avatar_cache.clear();
        let avatar = backend.resolve_current_avatar();
        emit(&app, EVENT_AVATAR, avatar.clone());
        return Ok(avatar);
    }

    // 所有文件读取、PNG 校验、原子写入与 base64 编码都在全局锁外完成。
    let saved =
        avatar::save_offline_skin(&data_dir, Path::new(trimmed)).map_err(|error| match error {
            SkinSaveError::Validation { message, detail } => {
                ApiError::validation(message, "path", detail)
            }
            SkinSaveError::Io { message, retryable } => ApiError {
                code: "IO_ERROR".into(),
                message,
                retryable,
                field_errors: HashMap::new(),
            },
        })?;

    {
        let mut data = backend.data.lock().unwrap();
        let mut next = data.state.config.clone();
        next.offline_skin = Some(saved.destination.to_string_lossy().into_owned());
        let expected = data.revisions.settings;
        backend.save_config(&mut data, next, expected)?;
        data.touch(StateResource::Accounts);
    }
    backend.avatar_cache.store_saved(&saved);
    let avatar = backend.resolve_current_avatar();
    emit(&app, EVENT_AVATAR, avatar.clone());
    Ok(avatar)
}

/// 查询登录会话。
#[tauri::command]
pub fn get_login_session(
    backend: State<'_, Backend>,
    auth_session_id: String,
) -> Result<LoginSessionInfo, ApiError> {
    let session = find_session(&backend, &auth_session_id)?;
    Ok(match session {
        LoginSession::Microsoft(session) => session_info(&auth_session_id, session.status()),
        LoginSession::External(session) => session.status(),
    })
}

/// Microsoft 只有一个 Java 档案，重复选择该档案时返回已完成状态。
#[tauri::command]
pub fn select_login_profile(
    backend: State<'_, Backend>,
    auth_session_id: String,
    profile_id: Option<String>,
) -> Result<LoginSessionInfo, ApiError> {
    let status = match find_session(&backend, &auth_session_id)? {
        LoginSession::Microsoft(session) => session.status(),
        LoginSession::External(session) => return session.select(profile_id.as_deref()),
    };
    if let microsoft::Status::Succeeded(account_id) = &status {
        if profile_id
            .as_deref()
            .is_none_or(|id| account_id == id || account_id.strip_prefix("microsoft:") == Some(id))
        {
            return Ok(session_info(&auth_session_id, status));
        }
        return Err(ApiError::validation(
            "该角色不属于此登录会话。",
            "profileId",
            "请使用此会话的 Minecraft 档案 ID。",
        ));
    }
    Err(ApiError {
        code: "CONFLICT".into(),
        message: "此登录会话没有可选择的角色。".into(),
        retryable: false,
        field_errors: Default::default(),
    })
}

#[tauri::command]
pub fn cancel_login(
    backend: State<'_, Backend>,
    auth_session_id: String,
) -> Result<LoginSessionInfo, ApiError> {
    let session = find_session(&backend, &auth_session_id)?;
    Ok(match session {
        LoginSession::Microsoft(session) => session_info(&auth_session_id, session.cancel()),
        LoginSession::External(session) => session.cancel(),
    })
}

#[derive(Clone)]
pub(crate) enum LoginSession {
    Microsoft(Arc<Session>),
    External(Arc<ExternalSession>),
}

impl LoginSession {
    pub fn retain(&self) -> bool {
        match self {
            Self::Microsoft(session) => session.retain(),
            Self::External(session) => session.retain(),
        }
    }
}

fn find_session(backend: &Backend, id: &str) -> Result<LoginSession, ApiError> {
    backend
        .login_sessions
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or_else(|| ApiError {
            code: "NOT_FOUND".into(),
            message: "登录会话不存在。".into(),
            retryable: false,
            field_errors: Default::default(),
        })
}

pub(crate) fn session_info(id: &str, status: microsoft::Status) -> LoginSessionInfo {
    let auth_session_id = id.into();
    match status {
        microsoft::Status::Awaiting { url, user_code } => LoginSessionInfo::Variant0 {
            auth_session_id,
            authorization_url: url,
            user_code,
            state: serde_json::json!("awaitingAuthorization"),
        },
        microsoft::Status::Succeeded(account_id) => LoginSessionInfo::Variant2 {
            auth_session_id,
            account_id,
            state: serde_json::json!("succeeded"),
        },
        microsoft::Status::Failed(error) => LoginSessionInfo::Variant3 {
            auth_session_id,
            error: crate::schema_dto::generated::accounts::ApiError {
                code: error
                    .code
                    .parse()
                    .expect("login error code must match the account schema"),
                message: error.message.clone(),
                retryable: error.retryable,
                field_errors: error.field_errors.clone(),
            },
            state: serde_json::json!("failed"),
        },
        microsoft::Status::Cancelled | microsoft::Status::Expired => {
            let state = if matches!(status, microsoft::Status::Cancelled) {
                "cancelled"
            } else {
                "expired"
            };
            serde_json::from_value(serde_json::json!({"state": state, "authSessionId": id}))
                .expect("login terminal state must match the account schema")
        }
    }
}

fn internal_error(message: &str) -> ApiError {
    ApiError {
        code: "INTERNAL_ERROR".into(),
        message: message.into(),
        retryable: true,
        field_errors: Default::default(),
    }
}
