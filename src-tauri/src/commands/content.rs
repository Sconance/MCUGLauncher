//! 内容搜索、版本、加载器和收藏命令。

use tauri::{AppHandle, State};

use super::{generated_id, mod_download::error};
use crate::{
    core::mod_sources::{self, mcmod, modrinth, modrinth_search},
    model::{
        ApiError, ContentSearchResult, FavoriteInfo, ResourceKeyInfo, ResourceVersionInfo,
        ResourceVersionsInfo, SavedInfo,
    },
    runtime::StateResource,
    state::Backend,
};

#[allow(unused_imports)]
pub use super::modrinth_pack::{confirm_pack, preview_pack};
#[allow(unused_imports)]
pub use super::vanilla::{install_loader, install_vanilla, list_loaders, list_vanilla_versions};

/// 查询当前模组索引。桌面端默认使用 Modrinth。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn search_content(
    backend: State<'_, Backend>,
    category: String,
    query: String,
    game: Option<String>,
    loader: Option<String>,
    game_versions: Option<Vec<String>>,
    loaders: Option<Vec<String>>,
    excluded_loaders: Option<Vec<String>>,
    categories: Option<Vec<String>>,
    excluded_categories: Option<Vec<String>>,
) -> Result<ContentSearchResult, ApiError> {
    if category != "mod" {
        return Err(ApiError::unsupported("search_content"));
    }
    let (source, items) = if matches!(std::env::var("MCUG_MOD_INDEX").as_deref(), Ok("mcmod")) {
        let items = backend
            .mod_catalog
            .lock()
            .await
            .search(query.trim())
            .await
            .map_err(|failure| error("NETWORK_ERROR", failure))?;
        ("mcmod", items)
    } else {
        let client = mod_sources::client().map_err(modrinth_error)?;
        let mut merged_versions = game_versions.unwrap_or_default();
        if let Some(single_game) = game.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            merged_versions.push(single_game.to_owned());
        }
        let mut merged_loaders = loaders.unwrap_or_default();
        if let Some(single_loader) = loader.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            merged_loaders.push(single_loader.to_owned());
        }
        let filters = modrinth_search::SearchFilters {
            game_versions: merged_versions,
            loaders: merged_loaders,
            excluded_loaders: excluded_loaders.unwrap_or_default(),
            categories: categories.unwrap_or_default(),
            excluded_categories: excluded_categories.unwrap_or_default(),
        };
        let items = modrinth_search::search(&client, query.trim(), &filters)
            .await
            .map_err(modrinth_error)?;
        ("modrinth", items)
    };
    Ok(ContentSearchResult {
        category,
        request_id: generated_id(source),
        items,
    })
}

/// 按项目来源查询真实版本和下载文件。
#[tauri::command]
pub async fn list_content_versions(
    backend: State<'_, Backend>,
    id: String,
    request_id: Option<String>,
    game: Option<String>,
    loader: Option<String>,
    #[allow(unused_variables)] category: Option<String>,
    #[allow(unused_variables)] instance: Option<String>,
) -> Result<ResourceVersionsInfo, ApiError> {
    let modrinth_id = id.strip_prefix(modrinth::PROJECT_PREFIX);
    let mcmod_id = id.strip_prefix(mcmod::PROJECT_PREFIX);
    if modrinth_id.is_none() && mcmod_id.is_none() {
        return Err(ApiError::unsupported("list_content_versions"));
    }
    let game = game.as_deref().unwrap_or_default().trim();
    let loader = loader.unwrap_or_default().trim().to_ascii_lowercase();
    let client =
        mod_sources::client().map_err(|failure| error("NETWORK_ERROR", failure.without_url()))?;
    let versions = if let Some(project_id) = modrinth_id {
        if project_id.is_empty() || !project_id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err(ApiError::validation(
                "无法读取模组版本。",
                "id",
                "Modrinth 项目 ID 无效。",
            ));
        }
        modrinth::versions(&client, project_id, game, &loader)
            .await
            .map_err(modrinth_error)?
    } else {
        let entry_id: u32 = mcmod_id
            .and_then(|value| value.parse().ok())
            .filter(|id| *id != 0)
            .ok_or_else(|| {
                ApiError::validation("无法读取模组词条。", "id", "MC 百科词条 ID 无效。")
            })?;
        let sources = mcmod::sources(&client, entry_id)
            .await
            .map_err(|failure| error("NETWORK_ERROR", failure))?;
        mod_sources::versions(&client, sources, game, &loader)
            .await
            .map_err(|failure| {
                let code = if failure.kind() == std::io::ErrorKind::PermissionDenied {
                    "AUTH_REQUIRED"
                } else {
                    "NETWORK_ERROR"
                };
                error(code, failure)
            })?
    };
    let items = versions
        .iter()
        .map(|version| ResourceVersionInfo {
            id: version.id.clone(),
            name: version.name.clone(),
            files: vec![version.file.filename.clone()],
            game_versions: version.game_versions.clone(),
            loaders: version.loaders.clone(),
            version_type: version.version_type.clone(),
        })
        .collect();
    let token = if versions.is_empty() {
        String::new()
    } else {
        backend.mod_downloads.lock().unwrap().remember(versions)
    };
    Ok(ResourceVersionsInfo {
        request_id: request_id
            .filter(|request| !request.is_empty())
            .unwrap_or(id),
        token,
        game: if game.is_empty() {
            "不限游戏版本"
        } else {
            game
        }
        .into(),
        loader: if loader.is_empty() {
            "不限加载器"
        } else {
            &loader
        }
        .into(),
        items,
    })
}

/// 读取项目详情（Modrinth 完整 Markdown 描述、图库、兼容性与外链）。
#[tauri::command]
pub async fn get_content_detail(id: String) -> Result<modrinth::ProjectDetail, ApiError> {
    let Some(project_id) = id.strip_prefix(modrinth::PROJECT_PREFIX) else {
        return Err(ApiError::unsupported("get_content_detail"));
    };
    if project_id.is_empty()
        || !project_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(ApiError::validation(
            "无法读取模组详情。",
            "id",
            "Modrinth 项目 ID 无效。",
        ));
    }
    let client =
        mod_sources::client().map_err(|failure| error("NETWORK_ERROR", failure.without_url()))?;
    modrinth::project_detail(&client, project_id)
        .await
        .map_err(modrinth_error)
}

fn modrinth_error(failure: reqwest::Error) -> ApiError {
    if failure.status() == Some(reqwest::StatusCode::NOT_FOUND) {
        return error("NOT_FOUND", "Modrinth 项目不存在。");
    }
    error(
        "NETWORK_ERROR",
        format!("Modrinth 请求失败：{}", failure.without_url()),
    )
}

/// 收藏或取消收藏资源项目。
#[tauri::command]
pub fn toggle_bookmark(
    #[allow(unused_variables)] app: AppHandle,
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
