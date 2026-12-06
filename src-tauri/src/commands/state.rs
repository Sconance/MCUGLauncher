//! 概览、实例目录、服务器收藏和内容收藏查询命令。
//!
//! 这些命令只负责读取或切换稳定 ID；资源数据通过 `ResourceSnapshot` 返回，
//! 前端据此执行 epoch/revision 校验。

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};
use tauri::{AppHandle, State};

use super::settings::game_root_error;
use crate::{
    demo::StateResource,
    local_instances,
    model::{
        ApiError, InstanceCatalogInfo, LauncherOverview, ResourceKeyInfo, ResourceSnapshot,
        SavedInfo, SettingsInfo, VersionChoice, VersionGroupInfo,
    },
    state::Backend,
};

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
    let mut groups = BTreeMap::<String, Vec<VersionChoice>>::new();

    for root in roots {
        let path = Path::new(&root);
        let catalog = local_instances::scan(path).map_err(|error| game_root_error(path, error))?;
        combined.items.extend(catalog.items);
        for group in catalog.version_groups {
            groups
                .entry(group.label)
                .or_default()
                .extend(group.versions);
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
    #[allow(unused_variables)] app: AppHandle,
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
