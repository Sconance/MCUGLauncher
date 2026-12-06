//! 账号、头像和登录会话命令。
//!
//! 登录状态是判别式会话；访问令牌不得通过 DTO 返回到前端。

use std::{collections::HashMap, path::Path};
use tauri::{AppHandle, State};

use super::{EVENT_AVATAR, emit};
use crate::{
    core::avatar::{self, SkinSaveError},
    demo::StateResource,
    model::{ApiError, AvatarInfo, LoginSessionInfo, ResourceKeyInfo, SavedInfo},
    state::Backend,
};

/// 读取当前账号头像。
///
/// 磁盘读取与 base64 编码均在 `backend.data` 锁外执行并走进程内缓存。
#[tauri::command]
pub fn read_avatar(backend: State<'_, Backend>) -> AvatarInfo {
    backend.resolve_current_avatar()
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
    {
        let mut data = backend.data.lock().unwrap();
        let _ = data.select_account(&account_id)?;
        let _ = data.mutating_snapshot(&[StateResource::Overview, StateResource::Accounts]);
    }
    let avatar = backend.resolve_current_avatar();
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
    {
        let mut data = backend.data.lock().unwrap();
        let _ = data.forget_account(&account_id)?;
        let _ = data.mutating_snapshot(&[StateResource::Overview, StateResource::Accounts]);
    }
    let avatar = backend.resolve_current_avatar();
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
