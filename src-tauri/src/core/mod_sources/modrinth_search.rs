//! 从 Modrinth 的公开搜索索引读取模组列表摘要。

use reqwest::{Client, Url};
use serde::Deserialize;

use super::modrinth::PROJECT_PREFIX;
use crate::model::ContentItem;

const MOD_LOADERS: &[&str] = &[
    "babric",
    "bta-babric",
    "cleanroom",
    "fabric",
    "forge",
    "java-agent",
    "legacy-fabric",
    "liteloader",
    "modloader",
    "neoforge",
    "nilloader",
    "ornithe",
    "quilt",
    "rift",
];

#[derive(Default)]
pub(crate) struct SearchFilters {
    pub(crate) game_versions: Vec<String>,
    pub(crate) loaders: Vec<String>,
    pub(crate) excluded_loaders: Vec<String>,
    pub(crate) categories: Vec<String>,
    pub(crate) excluded_categories: Vec<String>,
}

#[derive(Deserialize)]
struct SearchResponse {
    hits: Vec<Project>,
}

#[derive(Deserialize)]
struct Project {
    project_id: String,
    title: String,
    description: String,
    author: Option<String>,
    icon_url: Option<String>,
    downloads: u64,
    categories: Vec<String>,
    #[serde(default)]
    display_categories: Vec<String>,
    versions: Vec<String>,
}

impl From<Project> for ContentItem {
    fn from(project: Project) -> Self {
        let loaders = project
            .categories
            .iter()
            .filter(|category| MOD_LOADERS.contains(&category.as_str()))
            .cloned()
            .collect();
        Self {
            id: format!("{PROJECT_PREFIX}{}", project.project_id),
            category: "mod".into(),
            name: project.title,
            description: project.description,
            author: project.author.unwrap_or_default(),
            icon: project
                .icon_url
                .filter(|url| url.starts_with("https://"))
                .unwrap_or_default(),
            downloads: project.downloads.to_string(),
            tags: if project.display_categories.is_empty() {
                project.categories
            } else {
                project.display_categories
            },
            game_versions: project.versions,
            loaders,
        }
    }
}

fn push_unique_normalized(
    target: &mut Vec<String>,
    raw: &str,
    lowercase: bool,
    skip_vanilla: bool,
) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let normalized = if lowercase {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    };
    if skip_vanilla && normalized.eq_ignore_ascii_case("vanilla") {
        return;
    }
    if !target.contains(&normalized) {
        target.push(normalized);
    }
}

fn search_url(query: &str, filters: &SearchFilters) -> Url {
    let mut facets = vec![vec!["project_type:mod".to_owned()]];

    let mut versions = Vec::new();
    for v in &filters.game_versions {
        push_unique_normalized(&mut versions, v, false, false);
    }
    if !versions.is_empty() {
        facets.push(
            versions
                .into_iter()
                .map(|v| format!("versions:{v}"))
                .collect(),
        );
    }

    let mut loaders = Vec::new();
    for l in &filters.loaders {
        push_unique_normalized(&mut loaders, l, true, true);
    }
    if !loaders.is_empty() {
        facets.push(
            loaders
                .into_iter()
                .map(|l| format!("categories:{l}"))
                .collect(),
        );
    }

    let mut excluded_loaders = Vec::new();
    for l in &filters.excluded_loaders {
        push_unique_normalized(&mut excluded_loaders, l, true, true);
    }
    for l in excluded_loaders {
        facets.push(vec![format!("categories!={l}")]);
    }

    let mut categories = Vec::new();
    for c in &filters.categories {
        push_unique_normalized(&mut categories, c, true, false);
    }
    for c in categories {
        facets.push(vec![format!("categories:{c}")]);
    }

    let mut excluded_categories = Vec::new();
    for c in &filters.excluded_categories {
        push_unique_normalized(&mut excluded_categories, c, true, false);
    }
    for c in excluded_categories {
        facets.push(vec![format!("categories!={c}")]);
    }

    let mut url = Url::parse("https://api.modrinth.com/v2/search").expect("fixed Modrinth URL");
    url.query_pairs_mut()
        .append_pair("query", query)
        .append_pair("facets", &serde_json::json!(facets).to_string())
        .append_pair("limit", "100");
    url
}

pub(crate) async fn search(
    client: &Client,
    query: &str,
    filters: &SearchFilters,
) -> Result<Vec<ContentItem>, reqwest::Error> {
    let response = client
        .get(search_url(query, filters))
        .send()
        .await?
        .error_for_status()?
        .json::<SearchResponse>()
        .await?;
    Ok(response.hits.into_iter().map(ContentItem::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_filters_mods_without_treating_vanilla_as_a_loader() {
        for (loader, expected) in [
            (
                "Vanilla",
                serde_json::json!([["project_type:mod"], ["versions:1.21.1"]]),
            ),
            (
                "Fabric",
                serde_json::json!([
                    ["project_type:mod"],
                    ["versions:1.21.1"],
                    ["categories:fabric"]
                ]),
            ),
        ] {
            let url = search_url(
                "A & B",
                &SearchFilters {
                    game_versions: vec!["1.21.1".into()],
                    loaders: vec![loader.into()],
                    ..Default::default()
                },
            );
            let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(params["query"], "A & B");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&params["facets"]).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn search_supports_bta_babric_multiple_versions_and_exclusions() {
        let url = search_url(
            "",
            &SearchFilters {
                game_versions: vec!["1.21.1".into(), "1.20.1".into()],
                loaders: vec!["bta-babric".into(), "Fabric".into()],
                excluded_loaders: vec!["forge".into()],
                categories: vec!["optimization".into()],
                excluded_categories: vec!["cursed".into()],
            },
        );
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&params["facets"]).unwrap(),
            serde_json::json!([
                ["project_type:mod"],
                ["versions:1.21.1", "versions:1.20.1"],
                ["categories:bta-babric", "categories:fabric"],
                ["categories!=forge"],
                ["categories:optimization"],
                ["categories!=cursed"]
            ])
        );
    }
}
