//! 服务器收藏和在线探测命令。

use std::collections::HashMap;
use tauri::{AppHandle, State};

use super::generated_id;
use crate::{
    model::{ApiError, ResourceKeyInfo, SavedInfo, SavedServerInfo, ServerPingInfo},
    runtime::StateResource,
    state::Backend,
};

/// 按稳定 ID 新增或更新服务器收藏。
#[tauri::command]
pub fn save_server(
    #[allow(unused_variables)] app: AppHandle,
    backend: State<'_, Backend>,
    name: String,
    address: String,
    id: Option<String>,
    instance_id: Option<String>,
) -> Result<SavedInfo, ApiError> {
    let mut message = "服务器已添加。".to_string();
    {
        let mut data = backend.data.lock().unwrap();
        let mut servers = data.state.servers.clone();
        if let Some(id) = id.filter(|value| !value.is_empty()) {
            if let Some(server) = servers.iter_mut().find(|item| item.id == id) {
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
        } else if servers.iter().any(|item| item.address == address) {
            return Err(ApiError {
                code: "CONFLICT".into(),
                message: "这个地址已经在收藏里了。".into(),
                retryable: false,
                field_errors: HashMap::new(),
            });
        } else {
            servers.push(SavedServerInfo {
                id: generated_id("server"),
                name,
                address,
                instance_id,
            });
        }
        backend.save_list("servers.json", &servers)?;
        data.state.servers = servers;
        data.touch(StateResource::Servers);
    }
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
    #[allow(unused_variables)] app: AppHandle,
    backend: State<'_, Backend>,
    id: String,
) -> Result<SavedInfo, ApiError> {
    {
        let mut data = backend.data.lock().unwrap();
        let mut servers = data.state.servers.clone();
        let before = servers.len();
        servers.retain(|item| item.id != id);
        if servers.len() == before {
            return Err(ApiError {
                code: "NOT_FOUND".into(),
                message: "服务器收藏不存在。".into(),
                retryable: false,
                field_errors: HashMap::new(),
            });
        }
        backend.save_list("servers.json", &servers)?;
        data.state.servers = servers;
        data.touch(StateResource::Servers);
    }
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
