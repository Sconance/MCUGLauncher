use std::{collections::HashMap, fs::File, io::Read, path::Path};

use base64::Engine;
use serde::Deserialize;
use zip::ZipArchive;

const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_METADATA_BYTES: u64 = 256 * 1024;
const MAX_ICON_BYTES: u64 = 512 * 1024;

pub(super) struct Metadata {
    pub id: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub icon: Option<String>,
}

pub(super) struct ReadOutcome {
    pub metadata: Option<Metadata>,
    pub is_zip: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum IconField {
    Path(String),
    Sized(HashMap<String, String>),
}

impl IconField {
    fn resolve(self) -> Option<String> {
        match self {
            Self::Path(path) => {
                let trimmed = path.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            }
            Self::Sized(map) => map
                .into_iter()
                .filter(|(_, value)| !value.trim().is_empty())
                .max_by_key(|(size, _)| size.trim().parse::<u32>().unwrap_or(0))
                .map(|(_, value)| value.trim().to_owned()),
        }
    }
}

#[derive(Deserialize)]
struct FabricMetadata {
    id: String,
    name: Option<String>,
    version: Option<String>,
    icon: Option<IconField>,
}

#[derive(Deserialize)]
struct QuiltRoot {
    quilt_loader: QuiltLoader,
}

#[derive(Deserialize)]
struct QuiltLoader {
    id: String,
    version: Option<String>,
    metadata: Option<QuiltMetadata>,
}

#[derive(Deserialize)]
struct QuiltMetadata {
    name: Option<String>,
    icon: Option<IconField>,
}

#[derive(Deserialize)]
struct ForgeRoot {
    #[serde(rename = "logoFile")]
    logo_file: Option<String>,
    mods: Vec<ForgeModEntry>,
}

#[derive(Deserialize)]
struct ForgeModEntry {
    #[serde(alias = "modId")]
    id: String,
    #[serde(alias = "displayName")]
    name: Option<String>,
    version: Option<String>,
    #[serde(rename = "logoFile")]
    logo_file: Option<String>,
}

#[derive(Deserialize)]
struct LegacyMcModEntry {
    modid: String,
    name: Option<String>,
    version: Option<String>,
    #[serde(rename = "logoFile")]
    logo_file: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LegacyMcModRoot {
    List(Vec<LegacyMcModEntry>),
    Wrapped {
        #[serde(rename = "modList")]
        mod_list: Vec<LegacyMcModEntry>,
    },
}

pub(super) fn read(path: &Path, size: u64) -> ReadOutcome {
    if size > MAX_ARCHIVE_BYTES {
        return ReadOutcome {
            metadata: None,
            is_zip: false,
        };
    }
    let Ok(file) = File::open(path) else {
        return ReadOutcome {
            metadata: None,
            is_zip: false,
        };
    };
    let Ok(mut archive) = ZipArchive::new(file) else {
        return ReadOutcome {
            metadata: None,
            is_zip: false,
        };
    };

    if let Some(fabric) = entry(&mut archive, "fabric.mod.json", MAX_METADATA_BYTES)
        .and_then(|bytes| serde_json::from_slice::<FabricMetadata>(&bytes).ok())
        .filter(|meta| !meta.id.is_empty())
    {
        let declared_icon = fabric.icon.and_then(IconField::resolve);
        let icon = extract_icon_data_url(&mut archive, declared_icon.as_deref());
        return ReadOutcome {
            metadata: Some(Metadata {
                id: fabric.id,
                name: fabric.name,
                version: fabric.version,
                icon,
            }),
            is_zip: true,
        };
    }

    if let Some(quilt) = entry(&mut archive, "quilt.mod.json", MAX_METADATA_BYTES)
        .and_then(|bytes| serde_json::from_slice::<QuiltRoot>(&bytes).ok())
        .filter(|root| !root.quilt_loader.id.is_empty())
    {
        let (name, declared_icon) = match quilt.quilt_loader.metadata {
            Some(meta) => (meta.name, meta.icon.and_then(IconField::resolve)),
            None => (None, None),
        };
        let icon = extract_icon_data_url(&mut archive, declared_icon.as_deref());
        return ReadOutcome {
            metadata: Some(Metadata {
                id: quilt.quilt_loader.id,
                name,
                version: quilt.quilt_loader.version,
                icon,
            }),
            is_zip: true,
        };
    }

    for toml_name in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Some(root) = entry(&mut archive, toml_name, MAX_METADATA_BYTES)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| toml::from_str::<ForgeRoot>(&text).ok())
        {
            let root_logo = root.logo_file;
            if let Some(meta) = root.mods.into_iter().find(|item| !item.id.is_empty()) {
                let declared_icon = meta.logo_file.or(root_logo);
                let icon = extract_icon_data_url(&mut archive, declared_icon.as_deref());
                return ReadOutcome {
                    metadata: Some(Metadata {
                        id: meta.id,
                        name: meta.name,
                        version: meta.version,
                        icon,
                    }),
                    is_zip: true,
                };
            }
        }
    }

    if let Some(legacy) = entry(&mut archive, "mcmod.info", MAX_METADATA_BYTES)
        .and_then(|bytes| serde_json::from_slice::<LegacyMcModRoot>(&bytes).ok())
        .and_then(|root| match root {
            LegacyMcModRoot::List(items) => items.into_iter().find(|item| !item.modid.is_empty()),
            LegacyMcModRoot::Wrapped { mod_list } => {
                mod_list.into_iter().find(|item| !item.modid.is_empty())
            }
        })
    {
        let icon = extract_icon_data_url(&mut archive, legacy.logo_file.as_deref());
        return ReadOutcome {
            metadata: Some(Metadata {
                id: legacy.modid,
                name: legacy.name,
                version: legacy.version,
                icon,
            }),
            is_zip: true,
        };
    }

    ReadOutcome {
        metadata: None,
        is_zip: true,
    }
}

fn normalize_zip_path(raw: &str) -> Option<String> {
    let normalized = raw
        .trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_owned();
    (!normalized.is_empty()).then_some(normalized)
}

fn extract_icon_data_url(archive: &mut ZipArchive<File>, declared: Option<&str>) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(path) = declared.and_then(normalize_zip_path) {
        candidates.push(path);
    }
    for fallback in ["icon.png", "logo.png", "pack.png"] {
        if !candidates
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(fallback))
        {
            candidates.push(fallback.into());
        }
    }

    for candidate in &candidates {
        if let Some(bytes) = entry(archive, candidate, MAX_ICON_BYTES)
            && let Some(data_url) = encode_image_data_url(&bytes)
        {
            return Some(data_url);
        }
    }

    // 大小写不敏感兜底查找（部分 JAR 声明的路径与 ZIP 内条目大小写不一致）
    let mut matched_name: Option<String> = None;
    for index in 0..archive.len() {
        if let Ok(file) = archive.by_index(index) {
            let name = file.name();
            if candidates
                .iter()
                .any(|candidate| name.eq_ignore_ascii_case(candidate))
            {
                matched_name = Some(name.to_owned());
                break;
            }
        }
    }
    if let Some(name) = matched_name
        && let Some(bytes) = entry(archive, &name, MAX_ICON_BYTES)
    {
        return encode_image_data_url(&bytes);
    }
    None
}

fn encode_image_data_url(bytes: &[u8]) -> Option<String> {
    let mime = detect_image_mime(bytes)?;
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes[..8] == [137, 80, 78, 71, 13, 10, 26, 10] {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF89a" || &bytes[..6] == b"GIF87a") {
        return Some("image/gif");
    }
    None
}

fn entry(archive: &mut ZipArchive<File>, name: &str, max_bytes: u64) -> Option<Vec<u8>> {
    let file = archive.by_name(name).ok()?;
    if file.size() > max_bytes {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max_bytes + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max_bytes).then_some(bytes)
}
