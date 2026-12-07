use std::{
    fs, io,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};

use super::{
    avatar::{MAX_SKIN_BYTES, validate_skin_png},
    paths::{existing_child, same_filename, validate_filename},
};

#[derive(Debug)]
pub(crate) enum Error {
    Data(String),
    Path(String),
    Io(io::Error),
}

fn decode(data_url: &str) -> Result<Vec<u8>, Error> {
    let encoded = data_url
        .strip_prefix("data:image/png;base64,")
        .ok_or_else(|| Error::Data("需要 data:image/png;base64, 格式。".into()))?;
    if encoded.is_empty() || encoded.len() > MAX_SKIN_BYTES.div_ceil(3) * 4 {
        return Err(Error::Data("皮肤数据为空或超过 2 MB。".into()));
    }
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| Error::Data("Base64 内容无效。".into()))?;
    validate_skin_png(&bytes).map_err(Error::Data)?;
    let invalid = |_| Error::Data("PNG 图像不完整或无法解码。".into());
    let mut reader = png::Decoder::new(Cursor::new(&bytes))
        .read_info()
        .map_err(invalid)?;
    if reader.info().animation_control.is_some() {
        return Err(Error::Data("皮肤必须是静态 PNG。".into()));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| Error::Data("PNG 图像尺寸无效。".into()))?;
    reader.next_frame(&mut vec![0; size]).map_err(invalid)?;
    reader.finish().map_err(invalid)?;
    Ok(bytes)
}

fn protected_roots(config_dir: &Path) -> Vec<PathBuf> {
    let mut roots = vec![config_dir.to_path_buf()];
    if cfg!(windows) {
        roots.extend(
            [
                "SystemRoot",
                "ProgramFiles",
                "ProgramFiles(x86)",
                "ProgramData",
            ]
            .into_iter()
            .filter_map(std::env::var_os)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
        );
    } else {
        roots.extend(
            [
                "/bin", "/sbin", "/usr", "/etc", "/lib", "/lib64", "/sys", "/proc", "/dev",
                "/System", "/Library",
            ]
            .into_iter()
            .map(PathBuf::from),
        );
    }
    roots
}

fn destination(path: &Path, config_dir: &Path) -> Result<PathBuf, Error> {
    let invalid = || Error::Path("请选择已有目录中的 .png 文件路径。".into());
    let raw = path.as_os_str().as_encoded_bytes();
    if raw
        .last()
        .is_some_and(|byte| std::path::is_separator(char::from(*byte)))
    {
        return Err(invalid());
    }
    let name = path.file_name().ok_or_else(invalid)?;
    validate_filename(name).map_err(|_| invalid())?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err(invalid());
    }
    let parent = path.parent().ok_or_else(invalid)?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let parent = parent.canonicalize().map_err(|_| invalid())?;
    if !parent.is_dir() {
        return Err(invalid());
    }
    let protected = protected_roots(config_dir)
        .into_iter()
        .filter_map(|root| root.canonicalize().ok())
        .any(|root| {
            parent.components().count() >= root.components().count()
                && parent
                    .components()
                    .zip(root.components())
                    .all(|(part, root)| same_filename(part.as_os_str(), root.as_os_str()))
        });
    if protected {
        return Err(Error::Path(
            "不能导出到启动器数据目录或受保护的系统目录。".into(),
        ));
    }
    let target = parent.join(name);
    match fs::symlink_metadata(&target) {
        Ok(_) => {
            let existing = existing_child(&parent, name).map_err(|_| invalid())?;
            if !existing.is_file() {
                return Err(invalid());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(Error::Io(error)),
    }
    Ok(target)
}

pub(crate) fn export(path: &Path, data_url: &str, config_dir: &Path) -> Result<(), Error> {
    let bytes = decode(data_url)?;
    let target = destination(path, config_dir)?;
    let parent = target.parent().expect("validated export path has a parent");
    let mut staging = tempfile::NamedTempFile::new_in(parent).map_err(Error::Io)?;
    staging.write_all(&bytes).map_err(Error::Io)?;
    staging
        .persist(target)
        .map_err(|error| Error::Io(error.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::avatar::encode_png_data_url;
    use tempfile::TempDir;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![0; (width * height * 4) as usize])
            .unwrap();
        bytes
    }

    #[test]
    fn exports_valid_png_and_replaces_regular_file() {
        let temp = TempDir::new().unwrap();
        let target = temp.path().join("skin.PNG");
        for height in [32, 64] {
            let bytes = png(64, height);
            export(
                &target,
                &encode_png_data_url(&bytes),
                &temp.path().join("data"),
            )
            .unwrap();
            assert_eq!(fs::read(&target).unwrap(), bytes);
        }
    }

    #[test]
    fn rejects_invalid_data_without_touching_destination() {
        let temp = TempDir::new().unwrap();
        let target = temp.path().join("skin.png");
        fs::write(&target, b"original").unwrap();
        let valid = png(64, 64);
        for data in [
            "data:image/jpeg;base64,AAAA".into(),
            "data:image/png;base64,%%%".into(),
            "data:image/png;base64,".into(),
            encode_png_data_url(b"not PNG"),
            encode_png_data_url(&valid[..33]),
            encode_png_data_url(&png(32, 32)),
            format!(
                "data:image/png;base64,{}",
                "A".repeat(MAX_SKIN_BYTES.div_ceil(3) * 4 + 4)
            ),
        ] {
            assert!(matches!(
                export(&target, &data, temp.path()),
                Err(Error::Data(_))
            ));
        }
        assert_eq!(fs::read(target).unwrap(), b"original");
    }

    #[test]
    fn rejects_directories_invalid_filenames_and_protected_paths() {
        let temp = TempDir::new().unwrap();
        let protected = temp.path().join("data");
        fs::create_dir(&protected).unwrap();
        let folder = temp.path().join("folder.png");
        fs::create_dir(&folder).unwrap();
        let data = encode_png_data_url(&png(64, 64));
        for target in [
            folder,
            temp.path().join("skin.jpg"),
            temp.path().join("NUL.png"),
            temp.path().join("skin.png/"),
            temp.path().join("missing/skin.png"),
            protected.join("skin.png"),
        ] {
            assert!(
                matches!(export(&target, &data, &protected), Err(Error::Path(_))),
                "{target:?}"
            );
        }
        assert!(!protected.join("skin.png").exists());
    }
}
