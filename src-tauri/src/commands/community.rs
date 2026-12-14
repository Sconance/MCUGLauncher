//! 社区公告、推荐和语录命令。
//!
//! 社区资源独立维护 revision；社区刷新失败不应影响实例和设置资源。

use tauri::{AppHandle, State};

use super::{EVENT_COMMUNITY, emit};
use crate::{
    model::{ApiError, RecommendationInfo, ResourceKeyInfo, ResourceSnapshot, SavedInfo},
    runtime::StateResource,
    state::Backend,
};

/// 读取社区公告、推荐与语录。
#[tauri::command]
pub fn get_community(backend: State<'_, Backend>) -> ResourceSnapshot {
    let data = backend.data.lock().unwrap();
    data.resource_snapshot(data.revisions.community, data.community.clone())
}

/// 刷新本地社区快照，当前没有远程源。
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
) -> Result<SavedInfo, ApiError> {
    let community = {
        let mut data = backend.data.lock().unwrap();
        backend.save_list("recommendations.json", &items)?;
        data.community.recommendations = items;
        data.touch(StateResource::Community);
        data.community.clone()
    };
    emit(&app, EVENT_COMMUNITY, community);
    Ok(SavedInfo::changed(
        "本地内容已更新。",
        vec![ResourceKeyInfo {
            kind: "community".into(),
            instance_id: None,
        }],
        Vec::new(),
    ))
}
