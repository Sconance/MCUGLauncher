use std::{
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
};

use tempfile::NamedTempFile;

use crate::core::{
    file_download::{FileIntegrity, stage_file},
    paths::{check_available, existing_child, rename_noclobber, validate_filename},
};

use super::{
    mods_dir, optional_mods_dir,
    scan::{enabled, id, other_name},
};

pub(crate) fn install_destination(root: &Path, name: &OsStr) -> io::Result<PathBuf> {
    validate_filename(name)?;
    if enabled(name) != Some(true) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "安装文件必须为 JAR。",
        ));
    }
    check_available(&mods_dir(root, true)?, name)
}

pub(crate) fn stage_install(
    root: &Path,
    client: &reqwest::blocking::Client,
    url: &str,
    integrity: &FileIntegrity<'_>,
) -> io::Result<NamedTempFile> {
    stage_file(client, url, &mods_dir(root, false)?, integrity)
}

pub(crate) fn publish(root: &Path, destination: &Path, staged: NamedTempFile) -> io::Result<()> {
    let directory = mods_dir(root, false)?;
    if destination.parent() != Some(directory.as_path()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "模组目录已变更。",
        ));
    }
    let destination = check_available(
        &directory,
        destination.file_name().expect("validated destination"),
    )?;
    staged
        .persist_noclobber(destination)
        .map_err(|failure| failure.error)?;
    Ok(())
}

pub(crate) fn toggle(root: &Path, mod_id: &str, desired: bool) -> io::Result<(String, bool)> {
    let (directory, name, current) = locate(root, mod_id, Some(desired))?;
    if current == desired {
        existing_child(&directory, &name)?;
        return Ok((id(&name), false));
    }

    let source = existing_child(&directory, &name)?;
    let target_name = other_name(&name, current);
    let target = check_available(&directory, &target_name)?;
    rename_noclobber(&source, &target)?;
    Ok((id(&target_name), true))
}

pub(crate) fn delete(root: &Path, mod_id: &str) -> io::Result<()> {
    let (directory, name, _) = locate(root, mod_id, None)?;
    fs::remove_file(existing_child(&directory, &name)?)
}

fn locate(
    root: &Path,
    mod_id: &str,
    desired: Option<bool>,
) -> io::Result<(PathBuf, OsString, bool)> {
    if !mod_id
        .strip_prefix("mod-")
        .is_some_and(|hash| hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "无效的模组 ID。",
        ));
    }
    let Some(directory) = optional_mods_dir(root)? else {
        return Err(missing());
    };
    let mut already_toggled = None;
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(current) = enabled(&name) else {
            continue;
        };
        if id(&name) == mod_id {
            validate_filename(&name)?;
            if !entry.file_type()?.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "模组必须是普通文件。",
                ));
            }
            return Ok((directory, name, current));
        }
        if desired == Some(current)
            && id(&other_name(&name, current)) == mod_id
            && entry.file_type()?.is_file()
        {
            already_toggled = Some((name, current));
        }
    }
    already_toggled
        .map(|(name, current)| (directory, name, current))
        .ok_or_else(missing)
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "模组不存在。")
}
