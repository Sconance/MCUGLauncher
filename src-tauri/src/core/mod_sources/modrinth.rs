//! 根据 Modrinth 项目 ID 或 slug 查询版本和下载文件。

use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};

use super::{ModFile, ModVersion, valid_file};

pub(crate) const PROJECT_PREFIX: &str = "modrinth:";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDonationLink {
    pub id: String,
    pub platform: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLicense {
    pub id: String,
    pub name: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGalleryItem {
    pub url: String,
    pub raw_url: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub featured: bool,
    pub created: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDetail {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub body: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub followers: u64,
    pub categories: Vec<String>,
    pub additional_categories: Vec<String>,
    pub loaders: Vec<String>,
    pub game_versions: Vec<String>,
    pub client_side: String,
    pub server_side: String,
    pub project_type: String,
    pub published: String,
    pub updated: String,
    pub issues_url: Option<String>,
    pub source_url: Option<String>,
    pub wiki_url: Option<String>,
    pub discord_url: Option<String>,
    pub donation_urls: Vec<ProjectDonationLink>,
    pub license: Option<ProjectLicense>,
    pub gallery: Vec<ProjectGalleryItem>,
    pub project_url: String,
}

#[derive(Deserialize)]
struct RawDonationUrl {
    #[serde(default)]
    id: String,
    #[serde(default)]
    platform: String,
    #[serde(default)]
    url: String,
}

#[derive(Deserialize)]
struct RawLicense {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize)]
struct RawGalleryItem {
    #[serde(default)]
    url: String,
    #[serde(default)]
    raw_url: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    featured: bool,
    #[serde(default)]
    created: String,
    #[serde(default)]
    ordering: i64,
}

#[derive(Deserialize)]
struct RawProject {
    id: String,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    followers: u64,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    additional_categories: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    client_side: String,
    #[serde(default)]
    server_side: String,
    #[serde(default)]
    project_type: String,
    #[serde(default)]
    published: String,
    #[serde(default)]
    updated: String,
    #[serde(default)]
    issues_url: Option<String>,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    wiki_url: Option<String>,
    #[serde(default)]
    discord_url: Option<String>,
    #[serde(default)]
    donation_urls: Vec<RawDonationUrl>,
    #[serde(default)]
    license: Option<RawLicense>,
    #[serde(default)]
    gallery: Vec<RawGalleryItem>,
}

fn sanitize_http_url(raw: Option<String>) -> Option<String> {
    let trimmed = raw?.trim().to_owned();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = Url::parse(&trimmed).ok()?;
    matches!(parsed.scheme(), "https" | "http").then_some(trimmed)
}

pub(crate) async fn project_detail(
    client: &Client,
    slug: &str,
) -> Result<ProjectDetail, reqwest::Error> {
    let mut url = Url::parse("https://api.modrinth.com/v2/project/").expect("fixed Modrinth URL");
    url.path_segments_mut()
        .expect("hierarchical URL")
        .pop_if_empty()
        .push(slug);
    let mut raw = client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .json::<RawProject>()
        .await?;

    raw.gallery.sort_by_key(|item| item.ordering);
    let gallery = raw
        .gallery
        .into_iter()
        .filter_map(|item| {
            let url = sanitize_http_url(Some(item.url))?;
            Some(ProjectGalleryItem {
                url,
                raw_url: sanitize_http_url(item.raw_url),
                title: item.title.filter(|v| !v.trim().is_empty()),
                description: item.description.filter(|v| !v.trim().is_empty()),
                featured: item.featured,
                created: item.created,
            })
        })
        .collect();

    let donation_urls = raw
        .donation_urls
        .into_iter()
        .filter_map(|item| {
            let url = sanitize_http_url(Some(item.url))?;
            let platform = if item.platform.trim().is_empty() {
                item.id.clone()
            } else {
                item.platform
            };
            Some(ProjectDonationLink {
                id: item.id,
                platform,
                url,
            })
        })
        .collect();

    let license = raw.license.and_then(|lic| {
        if lic.id.trim().is_empty() && lic.name.trim().is_empty() {
            None
        } else {
            Some(ProjectLicense {
                id: lic.id,
                name: lic.name,
                url: sanitize_http_url(lic.url),
            })
        }
    });

    let route_kind = match raw.project_type.as_str() {
        "modpack" => "modpack",
        "resourcepack" => "resourcepack",
        "shader" => "shader",
        "datapack" => "datapack",
        "plugin" => "plugin",
        _ => "mod",
    };
    let page_slug = if raw.slug.trim().is_empty() {
        raw.id.as_str()
    } else {
        raw.slug.as_str()
    };
    let project_url = format!("https://modrinth.com/{route_kind}/{page_slug}");

    Ok(ProjectDetail {
        id: format!("{PROJECT_PREFIX}{}", raw.id),
        slug: raw.slug,
        title: raw.title,
        description: raw.description,
        body: raw.body,
        icon_url: sanitize_http_url(raw.icon_url),
        downloads: raw.downloads,
        followers: raw.followers,
        categories: raw.categories,
        additional_categories: raw.additional_categories,
        loaders: raw.loaders,
        game_versions: raw.game_versions,
        client_side: raw.client_side,
        server_side: raw.server_side,
        project_type: raw.project_type,
        published: raw.published,
        updated: raw.updated,
        issues_url: sanitize_http_url(raw.issues_url),
        source_url: sanitize_http_url(raw.source_url),
        wiki_url: sanitize_http_url(raw.wiki_url),
        discord_url: sanitize_http_url(raw.discord_url),
        donation_urls,
        license,
        gallery,
        project_url,
    })
}

#[derive(Deserialize)]
struct Version {
    id: String,
    name: String,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    version_type: Option<String>,
    files: Vec<VersionFile>,
}

#[derive(Deserialize)]
struct VersionFile {
    filename: String,
    url: String,
    size: u64,
    hashes: Hashes,
    primary: bool,
}

#[derive(Deserialize)]
struct Hashes {
    sha1: String,
}

pub(crate) async fn versions(
    client: &Client,
    slug: &str,
    game: &str,
    loader: &str,
) -> Result<Vec<ModVersion>, reqwest::Error> {
    let mut url = Url::parse("https://api.modrinth.com/v2/project/").expect("fixed Modrinth URL");
    url.path_segments_mut()
        .expect("hierarchical URL")
        .pop_if_empty()
        .extend([slug, "version"]);
    if !game.is_empty() {
        url.query_pairs_mut()
            .append_pair("game_versions", &serde_json::json!([game]).to_string());
    }
    if !loader.is_empty() {
        url.query_pairs_mut()
            .append_pair("loaders", &serde_json::json!([loader]).to_string());
    }
    let versions = client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .json::<Vec<Version>>()
        .await?;
    Ok(versions
        .into_iter()
        .filter_map(|version| {
            let file = version
                .files
                .into_iter()
                .filter_map(|file| {
                    let url = Url::parse(&file.url).ok()?;
                    if url.scheme() != "https"
                        || !matches!(url.host_str(), Some("cdn.modrinth.com"))
                        || !valid_file(&file.filename, &file.hashes.sha1)
                    {
                        return None;
                    }
                    Some((
                        file.primary,
                        ModFile {
                            filename: file.filename,
                            url,
                            size: file.size,
                            sha1: file.hashes.sha1,
                        },
                    ))
                })
                .max_by_key(|(primary, _)| *primary)?
                .1;
            Some(ModVersion {
                id: format!("{PROJECT_PREFIX}{}", version.id),
                name: version.name,
                file,
                game_versions: version.game_versions,
                loaders: version.loaders,
                version_type: version
                    .version_type
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| "release".into()),
            })
        })
        .collect())
}
