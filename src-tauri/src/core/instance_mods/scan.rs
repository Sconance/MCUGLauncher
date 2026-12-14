use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Duration,
};

use serde::Deserialize;
use sha1::{Digest, Sha1};

use crate::{
    core::paths::{display_path, existing_child},
    model::ModInfo,
};

use super::{metadata, optional_mods_dir};

const MODRINTH_VERSION_FILES_URL: &str = "https://api.modrinth.com/v2/version_files";
const MODRINTH_PROJECTS_URL: &str = "https://api.modrinth.com/v2/projects";

/// 进程内按 JAR SHA-1 缓存 Modrinth 精确匹配到的图标地址，避免重复联网查询。
static MODRINTH_ICON_CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();

fn icon_cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    MODRINTH_ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn enabled(name: &OsStr) -> Option<bool> {
    let path = Path::new(name);
    let extension = path.extension()?;
    if extension.eq_ignore_ascii_case(OsStr::new("jar")) {
        Some(true)
    } else if extension.eq_ignore_ascii_case(OsStr::new("disabled"))
        && Path::new(path.file_stem()?)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(OsStr::new("jar")))
    {
        Some(false)
    } else {
        None
    }
}

pub(super) fn other_name(name: &OsStr, enabled: bool) -> OsString {
    if enabled {
        let mut result = name.to_os_string();
        result.push(".disabled");
        result
    } else {
        Path::new(name)
            .file_stem()
            .expect("validated disabled JAR")
            .to_os_string()
    }
}

pub(super) fn id(name: &OsStr) -> String {
    format!("mod-{:x}", Sha1::digest(name.as_encoded_bytes()))
}

pub(crate) fn scan(root: &Path) -> io::Result<Vec<ModInfo>> {
    let Some(directory) = optional_mods_dir(root)? else {
        return Ok(Vec::new());
    };
    let mut items = Vec::new();
    let mut missing_icon_indices: Vec<(usize, PathBuf)> = Vec::new();

    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(enabled) = enabled(&name) else {
            continue;
        };
        if !entry.file_type()?.is_file() {
            continue;
        }
        let Ok(path) = existing_child(&directory, &name) else {
            continue;
        };
        let size = match fs::metadata(&path) {
            Ok(metadata) => metadata.len(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let file = name.to_string_lossy().into_owned();
        let jar_name = if enabled {
            name.clone()
        } else {
            other_name(&name, false)
        };
        let stem = Path::new(&jar_name)
            .file_stem()
            .unwrap_or(&jar_name)
            .to_string_lossy();
        let (fallback_name, fallback_version) = stem
            .match_indices('-')
            .map(|(index, _)| (&stem[..index], &stem[index + 1..]))
            .find(|(_, version)| version.starts_with(|ch: char| ch.is_ascii_digit()))
            .unwrap_or((&stem, ""));
        let outcome = metadata::read(&path, size);
        let info = outcome.metadata;
        let display_name = info
            .as_ref()
            .map(|info| {
                info.name
                    .as_deref()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&info.id)
            })
            .unwrap_or(fallback_name)
            .to_owned();
        let version = info
            .as_ref()
            .and_then(|info| info.version.as_deref())
            .filter(|version| !version.is_empty() && !version.contains("${"))
            .unwrap_or(fallback_version)
            .to_owned();
        let icon = info.and_then(|info| info.icon);
        let index = items.len();
        if icon.is_none() && outcome.is_zip && size >= 1024 {
            missing_icon_indices.push((index, path.clone()));
        }
        items.push(ModInfo {
            id: id(&name),
            name: display_name,
            file,
            version,
            enabled,
            path: display_path(&path),
            size: i64::try_from(size).map_err(io::Error::other)?,
            icon,
        });
    }

    // 对 JAR 内未附带图标的模组，仿照 PCL2 按文件 SHA-1 批量向 Modrinth 查询精确项目图标。
    if !missing_icon_indices.is_empty() {
        resolve_missing_icons_via_modrinth(&mut items, &missing_icon_indices);
    }

    items.sort_by(|left, right| {
        left.file
            .cmp(&right.file)
            .then_with(|| left.id.cmp(&right.id))
    });
    Ok(items)
}

fn sha1_file_hex(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).ok()?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Some(format!("{:x}", hasher.finalize()))
}

#[derive(Deserialize)]
struct ModrinthVersionFile {
    project_id: String,
}

#[derive(Deserialize)]
struct ModrinthProject {
    id: String,
    icon_url: Option<String>,
}

fn resolve_missing_icons_via_modrinth(items: &mut [ModInfo], missing: &[(usize, PathBuf)]) {
    let mut indexed_hashes: Vec<(usize, String)> = Vec::with_capacity(missing.len());
    let mut uncached_hashes: Vec<String> = Vec::new();

    for (index, path) in missing {
        let Some(hash) = sha1_file_hex(path) else {
            continue;
        };
        let cached = icon_cache().lock().unwrap().get(&hash).cloned();
        match cached {
            Some(url) => {
                items[*index].icon = url;
            }
            None => {
                if !uncached_hashes.contains(&hash) {
                    uncached_hashes.push(hash.clone());
                }
                indexed_hashes.push((*index, hash));
            }
        }
    }

    if uncached_hashes.is_empty() {
        return;
    }

    let Some(fetched) = fetch_modrinth_icons_by_sha1(&uncached_hashes) else {
        return;
    };

    {
        let mut cache = icon_cache().lock().unwrap();
        for hash in &uncached_hashes {
            cache.insert(hash.clone(), fetched.get(hash).cloned().flatten());
        }
    }

    for (index, hash) in indexed_hashes {
        if let Some(url) = fetched.get(&hash).and_then(Clone::clone) {
            items[index].icon = Some(url);
        }
    }
}

fn fetch_modrinth_icons_by_sha1(hashes: &[String]) -> Option<HashMap<String, Option<String>>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(4))
        .user_agent("MCUGLauncher/0.22 (mod-icon-resolver)")
        .build()
        .ok()?;

    let payload = serde_json::json!({
        "hashes": hashes,
        "algorithm": "sha1",
    });
    let versions: HashMap<String, ModrinthVersionFile> = client
        .post(MODRINTH_VERSION_FILES_URL)
        .json(&payload)
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .ok()?;

    let mut project_ids: Vec<String> = versions
        .values()
        .map(|entry| entry.project_id.clone())
        .collect();
    project_ids.sort();
    project_ids.dedup();

    let mut project_icons: HashMap<String, String> = HashMap::new();
    if !project_ids.is_empty() {
        let ids_json = serde_json::to_string(&project_ids).ok()?;
        let url =
            reqwest::Url::parse_with_params(MODRINTH_PROJECTS_URL, &[("ids", ids_json)]).ok()?;
        let projects: Vec<ModrinthProject> = client
            .get(url)
            .send()
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .ok()?;
        for project in projects {
            if let Some(url) = project.icon_url.filter(|url| !url.trim().is_empty()) {
                project_icons.insert(project.id, url);
            }
        }
    }

    let mut result = HashMap::with_capacity(hashes.len());
    for hash in hashes {
        let icon_url = versions
            .get(hash)
            .and_then(|version| project_icons.get(&version.project_id))
            .cloned();
        result.insert(hash.clone(), icon_url);
    }
    Some(result)
}
