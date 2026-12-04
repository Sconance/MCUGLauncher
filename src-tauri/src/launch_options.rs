//! Per-instance launch settings stored alongside the global launcher configuration.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{launcher_config::LauncherConfig, model::LaunchSettings};

const FILE_NAME: &str = "launch-options.json";

#[derive(Default, Deserialize, Serialize)]
struct Store {
    instances: BTreeMap<String, LaunchSettings>,
}

impl Store {
    fn load(config_dir: &Path) -> io::Result<Self> {
        match File::open(config_dir.join(FILE_NAME)) {
            Ok(file) => match serde_json::from_reader(file) {
                Ok(store) => Ok(store),
                Err(error) if !error.is_io() => Ok(Self::default()),
                Err(error) => Err(error.into()),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }
}

/// Resolve the current settings and whether they are inherited.
pub(crate) fn resolve(
    config_dir: &Path,
    instance_id: &str,
    global: &LauncherConfig,
) -> (LaunchSettings, bool) {
    if let Some(settings) = Store::load(config_dir)
        .ok()
        .and_then(|mut store| store.instances.remove(instance_id))
    {
        return (settings, false);
    }
    (
        LaunchSettings {
            auto_memory: global.auto_memory,
            full_screen: false,
            ram_mb: i64::from(global.ram),
            width: i64::from(global.width),
            height: i64::from(global.height),
            java: global.java.clone(),
            jvm_arguments: String::new(),
            window_title: "MCUG Launcher".into(),
            server: String::new(),
            auto_chinese: global.auto_chinese,
        },
        true,
    )
}

/// The caller serializes updates to the shared store. None clears the override.
pub(crate) fn save(
    config_dir: &Path,
    instance_id: String,
    settings: Option<LaunchSettings>,
) -> io::Result<()> {
    let mut store = Store::load(config_dir)?;
    if let Some(settings) = settings {
        store.instances.insert(instance_id, settings);
    } else if store.instances.remove(&instance_id).is_none() {
        return Ok(());
    }

    fs::create_dir_all(config_dir)?;
    replace_file(&config_dir.join(FILE_NAME), |file| {
        serde_json::to_writer_pretty(&mut *file, &store)?;
        file.write_all(b"\n")
    })
}

fn replace_file(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let mut temporary = NamedTempFile::new_in(path.parent().expect("file has a parent"))?;
    write(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn missing_instance_inherits_current_global_config() {
        let dir = TempDir::new().unwrap();
        let mut global = LauncherConfig::default();
        global.ram = 8192;
        global.java = "global-java".into();
        let (settings, inherited) = resolve(dir.path(), "instance", &global);
        assert!(inherited);
        assert_eq!(
            (settings.ram_mb, settings.java.as_str()),
            (8192, "global-java")
        );
    }

    #[test]
    fn saves_reads_and_clears_only_the_selected_override() {
        let dir = TempDir::new().unwrap();
        let global = LauncherConfig::default();
        let (mut settings, _) = resolve(dir.path(), "first", &global);
        settings.jvm_arguments = "-ea".into();
        settings.server = "example.org".into();
        save(dir.path(), "first".into(), Some(settings.clone())).unwrap();
        settings.jvm_arguments = "-Xms512M".into();
        save(dir.path(), "second".into(), Some(settings)).unwrap();
        let (saved, inherited) = resolve(dir.path(), "first", &global);
        assert!(!inherited);
        assert_eq!(saved.jvm_arguments, "-ea");
        assert_eq!(saved.server, "example.org");

        save(dir.path(), "first".into(), None).unwrap();
        assert!(resolve(dir.path(), "first", &global).1);
        assert_eq!(
            resolve(dir.path(), "second", &global).0.jvm_arguments,
            "-Xms512M"
        );
    }

    #[test]
    fn corrupt_file_inherits_global_settings_and_can_be_replaced() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(FILE_NAME), b"{").unwrap();
        let global = LauncherConfig::default();
        let (settings, inherited) = resolve(dir.path(), "instance", &global);
        assert!(inherited);
        assert_eq!(settings.ram_mb, i64::from(global.ram));
        save(dir.path(), "instance".into(), Some(settings)).unwrap();
        assert!(!resolve(dir.path(), "instance", &global).1);
    }

    #[test]
    fn failed_staging_keeps_the_previous_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(FILE_NAME);
        let (settings, _) = resolve(dir.path(), "instance", &LauncherConfig::default());
        save(dir.path(), "instance".into(), Some(settings)).unwrap();
        let previous = fs::read(&path).unwrap();
        let result = replace_file(&path, |file| {
            file.write_all(b"incomplete replacement")?;
            Err(io::Error::other("simulated write failure"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(path).unwrap(), previous);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
