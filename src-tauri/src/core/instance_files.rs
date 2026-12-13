//! 克隆与 ZIP 导出使用相同的文件范围，排除日志、账号、缓存及启动器配置。
use super::{
    instance_mods::game_dir,
    local_files::{copy_tree, invalid},
    paths::{check_available, existing_child, rename_noclobber, validate_filename},
};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(crate) struct Instance {
    pub version: PathBuf,
    pub game: PathBuf,
    pub name: String,
}

impl Instance {
    pub fn open(version: &Path) -> io::Result<Self> {
        let game = game_dir(version)?;
        let version = version.canonicalize()?;
        let name = version
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid("版本目录名称无效。"))?
            .to_string();
        let manifest = existing_child(&version, format!("{name}.json").as_ref())?;
        if !manifest.is_file() {
            return Err(invalid("实例版本文件不存在。"));
        }
        Ok(Self {
            version,
            game,
            name,
        })
    }

    pub fn versions(&self) -> &Path {
        self.version.parent().expect("validated versions directory")
    }

    pub fn fingerprint(&self) -> io::Result<[u8; 32]> {
        use sha2::{Digest, Sha256};
        let file = existing_child(&self.version, format!("{}.json", self.name).as_ref())?;
        Ok(Sha256::digest(fs::read(file)?).into())
    }

    // 同一根目录下的继承版本可能仍需要父版本的 JSON 或客户端 JAR。
    pub fn ensure_removable(&self) -> io::Result<()> {
        for entry in fs::read_dir(self.versions())? {
            let entry = entry?;
            if !entry.file_type()?.is_dir()
                || entry.file_name() == self.version.file_name().unwrap()
            {
                continue;
            }
            let dir = existing_child(self.versions(), &entry.file_name())?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| invalid("版本名编码无效。"))?;
            let file = match existing_child(&dir, format!("{name}.json").as_ref()) {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let Ok(meta) = serde_json::from_slice::<serde_json::Value>(&fs::read(file)?) else {
                continue;
            };
            if ["inheritsFrom", "jar"].iter().any(|k| {
                meta[*k]
                    .as_str()
                    .is_some_and(|id| super::paths::same_filename(id.as_ref(), self.name.as_ref()))
            }) {
                return Err(invalid(&format!("版本 {name} 依赖此实例，无法卸载。")));
            }
        }
        Ok(())
    }

    pub fn quarantine(&self) -> io::Result<PathBuf> {
        let root = self.versions().parent().unwrap();
        let trash = super::local_files::directory(root, ".mcugl-trash")?;
        // 先解除临时目录的自动清理，再移入用户文件。
        let folder = tempfile::Builder::new()
            .prefix("removed-")
            .tempdir_in(trash)?
            .keep();
        let target = folder.join(&self.name);
        rename_noclobber(&self.version, &target)?;
        Ok(target)
    }

    fn stage(&self, dir: &Path, name: &str, saves: bool, servers: bool) -> io::Result<()> {
        let src = existing_child(&self.version, format!("{}.json", self.name).as_ref())?;
        let mut metadata: serde_json::Value = serde_json::from_reader(File::open(src)?)?;
        if metadata["id"].as_str().is_none_or(str::is_empty) {
            return Err(invalid("无效的版本配置。"));
        }
        metadata["id"] = name.into();
        let jar = format!("{}.jar", self.name);
        if self.version.join(&jar).try_exists()? {
            fs::copy(
                existing_child(&self.version, jar.as_ref())?,
                dir.join(format!("{name}.jar")),
            )?;
            if metadata["jar"].as_str() == Some(&self.name) {
                metadata["jar"] = name.into();
            }
        }
        serde_json::to_writer_pretty(File::create(dir.join(format!("{name}.json")))?, &metadata)?;
        let mut entries = vec![
            "mods",
            "config",
            "defaultconfigs",
            "resourcepacks",
            "shaderpacks",
            "kubejs",
            "scripts",
            "options.txt",
            "optionsof.txt",
        ];
        if saves {
            entries.push("saves");
        }
        if servers {
            entries.push("servers.dat");
        }
        for item in entries {
            let src = match existing_child(&self.game, item.as_ref()) {
                Ok(src) => src,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let target = dir.join(item);
            if src.is_dir() {
                copy_tree(&src, &target)?;
            } else if src.is_file() {
                fs::copy(src, target)?;
            } else {
                return Err(invalid("不支持特殊文件。"));
            }
        }
        // 即使源实例使用共享目录，克隆也必须独立，避免意外加载未选择的共享存档。
        if !dir.join("mods").exists() {
            fs::create_dir(dir.join("mods"))?;
        }
        Ok(())
    }

    pub fn duplicate(&self, name: &str, saves: bool, servers: bool) -> io::Result<PathBuf> {
        let target = check_available(self.versions(), name.as_ref())?;
        let stage = tempfile::tempdir_in(self.versions())?;
        self.stage(stage.path(), name, saves, servers)?;
        rename_noclobber(stage.path(), &target)?;
        Ok(target)
    }

    pub fn export(&self, path: &Path, saves: bool, servers: bool) -> io::Result<()> {
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            return Err(invalid("请选择 ZIP 文件的绝对路径。"));
        }
        let parent = path
            .parent()
            .ok_or_else(|| invalid("缺少导出目录。"))?
            .canonicalize()?;
        let target = check_available(
            &parent,
            path.file_name().ok_or_else(|| invalid("缺少文件名。"))?,
        )?;
        let stage = tempfile::tempdir()?;
        self.stage(stage.path(), &self.name, saves, servers)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        let mut zip = ZipWriter::new(&mut tmp);
        archive(
            &mut zip,
            &stage.path().canonicalize()?,
            &format!("versions/{}/", self.name),
        )?;
        zip.finish()?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(target).map_err(|e| e.error)?;
        Ok(())
    }
}

fn archive<W: io::Write + io::Seek>(
    zip: &mut ZipWriter<W>,
    dir: &Path,
    prefix: &str,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        validate_filename(&name)?;
        let path = existing_child(dir, &name)?;
        let key = format!(
            "{prefix}{}",
            name.to_str().ok_or_else(|| invalid("文件名编码无效。"))?
        );
        let options = SimpleFileOptions::default();
        if path.is_dir() {
            let key = format!("{key}/");
            zip.add_directory(&key, options)?;
            archive(zip, &path, &key)?;
        } else {
            let mut file = File::open(path)?;
            zip.start_file(
                key,
                options.large_file(file.metadata()?.len() >= u32::MAX as u64),
            )?;
            io::copy(&mut file, zip)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_clone_and_archive_respect_choices() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let version = root.join("versions/base");
        fs::create_dir_all(&version).unwrap();
        fs::write(version.join("base.json"), r#"{"id":"base","jar":"base"}"#).unwrap();
        fs::write(version.join("base.jar"), "test").unwrap();
        fs::write(root.join("servers.dat"), "local").unwrap();
        fs::write(root.join("accounts.json"), "private").unwrap();
        fs::create_dir_all(root.join("saves/world")).unwrap();
        fs::write(root.join("saves/world/level.dat"), "test").unwrap();
        let source = Instance::open(&version).unwrap();
        assert!(source.duplicate("../bad", false, false).is_err());
        let copy = source.duplicate("copy", false, true).unwrap();
        assert!(copy.join("servers.dat").exists());
        assert!(copy.join("copy.jar").exists());
        assert!(!copy.join("saves").exists());
        assert_eq!(game_dir(&copy).unwrap(), copy);
        let metadata: serde_json::Value =
            serde_json::from_reader(File::open(copy.join("copy.json")).unwrap()).unwrap();
        assert_eq!(metadata["id"], "copy");
        assert_eq!(metadata["jar"], "copy");
        assert!(source.duplicate("copy", true, true).is_err());
        let path = root.join("export.zip");
        source.export(&path, true, false).unwrap();
        assert!(source.export(&path, true, false).is_err());
        let mut zip = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        assert!(zip.by_name("versions/base/saves/world/level.dat").is_ok());
        assert!(
            !zip.file_names()
                .any(|n| n.contains("servers.dat") || n.contains("accounts.json"))
        );
    }
}
