//! 本地文件复制仅遍历普通文件和目录。拒绝链接、设备文件和嵌套目标。
use super::paths::{check_available, existing_child};
use std::{fs, io, path::Path, path::PathBuf};

pub(crate) fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

pub(crate) fn directory(parent: &Path, name: &str) -> io::Result<PathBuf> {
    match existing_child(parent, name.as_ref()) {
        Ok(path) if path.is_dir() => Ok(path),
        Ok(_) => Err(invalid("预期目录的位置已存在文件。")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(check_available(parent, name.as_ref())?)?;
            existing_child(parent, name.as_ref())
        }
        Err(e) => Err(e),
    }
}

pub(crate) fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    if to.starts_with(from) {
        return Err(invalid("复制目标不能位于源目录内。"));
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let name = entry?.file_name();
        let src = existing_child(from, &name)?;
        let dst = to.join(name);
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else if src.is_file() {
            fs::copy(src, dst)?;
        } else {
            return Err(invalid("不支持特殊文件。"));
        }
    }
    Ok(())
}
