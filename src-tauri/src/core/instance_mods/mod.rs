//! Instance mod storage shared by management and downloads.

mod files;
mod metadata;
mod scan;

pub(crate) use files::{delete, install_destination, publish, stage_install, toggle};
pub(crate) use scan::scan;

use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

use crate::core::{game_launch::is_isolated_instance, paths::existing_child};

pub(crate) fn game_dir(instance: &Path) -> io::Result<PathBuf> {
    let versions = instance
        .parent()
        .filter(|path| path.file_name() == Some(OsStr::new("versions")));
    let root = versions
        .and_then(Path::parent)
        .filter(|_| instance.is_absolute())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "实例路径必须位于 versions 目录下。",
            )
        })?;
    let root = root.canonicalize()?;
    let versions = existing_child(&root, OsStr::new("versions"))?;
    let instance = existing_child(
        &versions,
        instance
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "实例路径缺少版本目录。"))?,
    )?;
    if !instance.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "实例路径不是目录。",
        ));
    }
    if is_isolated_instance(&instance) {
        return Ok(instance);
    }
    Ok(root)
}

fn mods_dir(root: &Path, create: bool) -> io::Result<PathBuf> {
    let name = OsStr::new("mods");
    if create {
        match fs::create_dir(root.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    let directory = existing_child(root, name)?;
    if !directory.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "mods 路径不是目录。",
        ));
    }
    Ok(directory)
}

fn optional_mods_dir(root: &Path) -> io::Result<Option<PathBuf>> {
    match mods_dir(root, false) {
        Ok(directory) => Ok(Some(directory)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
