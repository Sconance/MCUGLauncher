//! Tauri 命令按业务领域分组。
//!
//! 约定：
//! - 命令名使用 snake_case，前端通过 `invoke("命令名", { camelCase 参数 })` 调用；
//! - 命令返回语义化结果，失败通过 `Err(ApiError)` 抛出；
//! - 状态变更由前端在命令返回后重新调用查询命令获取，事件仅作为可选的推送优化。

use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

pub mod accounts;
pub mod community;
pub mod content;
pub(crate) mod external_login;
pub mod frontends;
pub(crate) mod instance_mods;
pub mod instances;
pub mod kernel;
pub mod launch;
pub(crate) mod login_sources;
mod maintenance;
pub(crate) mod mod_download;
pub(crate) mod modrinth_pack;
pub mod path_picker;
pub mod saves;
pub mod servers;
pub mod settings;
pub mod state;
pub mod tasks;
pub mod vanilla;

pub const EVENT_TASKS: &str = "launcher://tasks";
pub const EVENT_COMMUNITY: &str = "launcher://community";
pub const EVENT_AVATAR: &str = "launcher://avatar";
/// 设置资源发生变化时推送。
///
/// **当前前端没有监听任何 `launcher://` 事件**：它靠窗口聚焦时的
/// `refreshState()` 同步（`src/state/launcher.tsx`）。这些 emit 是为将来的
/// 事件驱动刷新预留的，目前发出但无人消费——不要据此假设界面会自动更新。
pub const EVENT_SETTINGS_CHANGED: &str = "launcher://settings";

pub(crate) fn emit<T: Serialize + Clone>(app: &AppHandle, event: &str, payload: T) {
    let _ = app.emit(event, payload);
}

pub(crate) fn generated_id(prefix: &str) -> String {
    let value = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("{prefix}-{value}")
}
