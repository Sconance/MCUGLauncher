use std::{fs::File, io::Read, path::Path};

use serde::Deserialize;
use zip::ZipArchive;

const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_METADATA_BYTES: u64 = 256 * 1024;

#[derive(Deserialize)]
pub(super) struct Metadata {
    #[serde(alias = "modId")]
    pub id: String,
    #[serde(alias = "displayName")]
    pub name: Option<String>,
    pub version: Option<String>,
}

#[derive(Deserialize)]
struct ForgeMetadata {
    mods: Vec<Metadata>,
}

pub(super) fn read(path: &Path, size: u64) -> Option<Metadata> {
    if size > MAX_ARCHIVE_BYTES {
        return None;
    }
    let mut archive = ZipArchive::new(File::open(path).ok()?).ok()?;
    if let Some(metadata) = entry(&mut archive, "fabric.mod.json")
        .and_then(|bytes| serde_json::from_slice::<Metadata>(&bytes).ok())
        .filter(|metadata| !metadata.id.is_empty())
    {
        return Some(metadata);
    }
    for name in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Some(metadata) = entry(&mut archive, name)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| toml::from_str::<ForgeMetadata>(&text).ok())
            .and_then(|data| {
                data.mods
                    .into_iter()
                    .find(|metadata| !metadata.id.is_empty())
            })
        {
            return Some(metadata);
        }
    }
    None
}

fn entry(archive: &mut ZipArchive<File>, name: &str) -> Option<Vec<u8>> {
    let file = archive.by_name(name).ok()?;
    if file.size() > MAX_METADATA_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_METADATA_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_METADATA_BYTES).then_some(bytes)
}
