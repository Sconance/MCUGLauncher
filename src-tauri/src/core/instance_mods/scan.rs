use std::{
    ffi::{OsStr, OsString},
    fs, io,
    path::Path,
};

use sha1::{Digest, Sha1};

use crate::{
    core::paths::{display_path, existing_child},
    model::ModInfo,
};

use super::{metadata, optional_mods_dir};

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
        let info = metadata::read(&path, size);
        let display_name = info
            .as_ref()
            .map(|info| {
                info.name
                    .as_deref()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&info.id)
            })
            .unwrap_or(fallback_name);
        let version = info
            .as_ref()
            .and_then(|info| info.version.as_deref())
            .filter(|version| !version.is_empty() && !version.contains("${"))
            .unwrap_or(fallback_version);
        items.push(ModInfo {
            id: id(&name),
            name: display_name.into(),
            file,
            version: version.into(),
            enabled,
            path: display_path(&path),
            size: i64::try_from(size).map_err(io::Error::other)?,
        });
    }
    items.sort_by(|left, right| {
        left.file
            .cmp(&right.file)
            .then_with(|| left.id.cmp(&right.id))
    });
    Ok(items)
}
