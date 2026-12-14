use super::{
    local_files::{copy_tree, directory, invalid},
    paths::{check_available, existing_child, rename_noclobber},
};
use crate::model::SaveBackupInfo;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn storage(config: &Path, game: &Path, create: bool) -> io::Result<PathBuf> {
    let child = |dir: &Path, name: &str| {
        if create {
            directory(dir, name)
        } else {
            existing_child(dir, name.as_ref())
        }
    };
    let base = child(&config.canonicalize()?, "backups")?;
    let key = format!("{:x}", Sha256::digest(game.as_os_str().as_encoded_bytes()));
    child(&base, &key)
}

fn worlds(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = existing_child(dir, &entry.file_name())?;
        match existing_child(&path, "level.dat".as_ref()) {
            Ok(level) if level.is_file() => names.push(
                entry
                    .file_name()
                    .into_string()
                    .map_err(|_| invalid("存档名称编码无效。"))?,
            ),
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
    }
    names.sort();
    Ok(names)
}

fn timestamp(id: &str) -> Option<OffsetDateTime> {
    let raw = id.strip_prefix("save-")?;
    if !raw.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    OffsetDateTime::from_unix_timestamp_nanos(raw.parse().ok()?).ok()
}

pub(crate) fn list(config: &Path, game: &Path) -> io::Result<Vec<SaveBackupInfo>> {
    let base = match storage(config, game, false) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    };
    let mut items = Vec::new();
    for entry in fs::read_dir(&base)? {
        let entry = entry?;
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        let Some(time) = timestamp(&id) else { continue };
        let dir = existing_child(&base, id.as_ref())?;
        let created = time.format(&Rfc3339).map_err(io::Error::other)?;
        items.push(SaveBackupInfo {
            id,
            created,
            worlds: worlds(&dir)?,
        });
    }
    items.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(items)
}

pub(crate) fn backup(config: &Path, game: &Path) -> io::Result<(String, usize)> {
    let source = existing_child(game, "saves".as_ref())?;
    let names = worlds(&source)?;
    if names.is_empty() {
        return Err(invalid("当前实例没有可备份的世界。"));
    }
    let base = storage(config, game, true)?;
    if base.starts_with(&source) {
        return Err(invalid("备份目录不能位于存档内。"));
    }
    let stage = tempfile::tempdir_in(&base)?;
    for name in &names {
        copy_tree(
            &existing_child(&source, name.as_ref())?,
            &stage.path().join(name),
        )?;
    }
    let id = format!("save-{}", OffsetDateTime::now_utc().unix_timestamp_nanos());
    rename_noclobber(stage.path(), &check_available(&base, id.as_ref())?)?;
    Ok((id, names.len()))
}

pub(crate) fn restore(config: &Path, game: &Path, id: &str, world: &str) -> io::Result<String> {
    timestamp(id).ok_or_else(|| invalid("无效的备份编号。"))?;
    let dir = existing_child(&storage(config, game, false)?, id.as_ref())?;
    let source = existing_child(&dir, world.as_ref())?;
    if !existing_child(&source, "level.dat".as_ref())?.is_file() {
        return Err(invalid("备份缺少世界数据。"));
    }
    let saves = directory(game, "saves")?;
    let (name, target) = match check_available(&saves, world.as_ref()) {
        Ok(target) => (world.to_owned(), target),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let name = format!(
                "{world}-restored-{}",
                OffsetDateTime::now_utc().unix_timestamp_nanos()
            );
            let target = check_available(&saves, name.as_ref())?;
            (name, target)
        }
        Err(e) => return Err(e),
    };
    let stage = tempfile::tempdir_in(&saves)?;
    let tmp = stage.path().join("world");
    copy_tree(&source, &tmp)?;
    rename_noclobber(&tmp, &target)?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_round_trip_does_not_overwrite_or_escape() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let game = directory(&root, "game").unwrap();
        let other = directory(&root, "other").unwrap();
        assert!(list(&root, &game).unwrap().is_empty());
        assert!(!root.join("backups").exists());
        let world = game.join("saves/世界");
        fs::create_dir_all(world.join("region")).unwrap();
        fs::write(world.join("level.dat"), "old").unwrap();
        fs::write(world.join("region/r.mca"), "chunk").unwrap();
        let (id, n) = backup(&root, &game).unwrap();
        assert_eq!(n, 1);
        assert_eq!(list(&root, &game).unwrap()[0].worlds, ["世界"]);
        assert!(list(&root, &other).unwrap().is_empty());
        assert!(restore(&root, &other, &id, "世界").is_err());
        assert!(restore(&root, &game, &id, "../世界").is_err());
        assert!(restore(&root, &game, "../other", "世界").is_err());
        fs::write(world.join("level.dat"), "new").unwrap();
        let name = restore(&root, &game, &id, "世界").unwrap();
        assert_ne!(name, "世界");
        let copy = game.join("saves").join(name);
        assert_eq!(fs::read_to_string(copy.join("level.dat")).unwrap(), "old");
        assert_eq!(
            fs::read_to_string(copy.join("region/r.mca")).unwrap(),
            "chunk"
        );
        assert_eq!(fs::read_to_string(world.join("level.dat")).unwrap(), "new");
    }
}
