use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::{self, Path, PathBuf},
    time::Duration,
};

use reqwest::blocking::Client;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

const VERSION: &str = "1.2.7";
const RELEASE_URL: &str = "https://github.com/yushijinhun/authlib-injector/releases/download";
const JAR: JarIntegrity = JarIntegrity {
    size: 344_477,
    sha256: "eaf14bc5acffc7d885bd5bd5942b99f36d6299302beae356b2fc5807fe42652b",
};
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);

struct JarIntegrity<'a> {
    size: u64,
    sha256: &'a str,
}

pub(crate) fn ensure_jar(config_dir: &Path, client: &Client) -> io::Result<PathBuf> {
    ensure_jar_with(config_dir, &JAR, |url, file| {
        let response = client
            .get(url)
            .timeout(DOWNLOAD_TIMEOUT)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(io::Error::other)?;
        io::copy(&mut response.take(JAR.size + 1), file)?;
        Ok(())
    })
}

fn ensure_jar_with(
    config_dir: &Path,
    integrity: &JarIntegrity<'_>,
    download: impl FnOnce(&str, &mut File) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let directory = path::absolute(config_dir)?.join("authlib-injector");
    let filename = format!("authlib-injector-{VERSION}.jar");
    let jar = directory.join(&filename);
    let install = || {
        match verify_jar(&jar, integrity) {
            Ok(()) => return Ok(()),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                ) => {}
            Err(error) => return Err(error),
        }

        fs::create_dir_all(&directory)?;
        let mut temp = NamedTempFile::new_in(&directory)?;
        download(
            &format!("{RELEASE_URL}/v{VERSION}/{filename}"),
            temp.as_file_mut(),
        )?;
        temp.flush()?;
        verify_jar(temp.path(), integrity)?;
        temp.as_file().sync_all()?;
        // A parallel launch may already have installed and opened the JAR.
        if let Err(error) = temp.persist(&jar)
            && verify_jar(&jar, integrity).is_err()
        {
            return Err(error.error);
        }
        Ok(())
    };
    install().map_err(|error| {
        io::Error::other(format!(
            "无法准备 authlib-injector {VERSION}（{error}）。请检查网络和缓存目录，或从官方 GitHub Release 下载并手动放置到 {}。",
            jar.display()
        ))
    })?;
    Ok(jar)
}

fn verify_jar(path: &Path, integrity: &JarIntegrity<'_>) -> io::Result<()> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() != integrity.size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "JAR 文件大小不符",
        ));
    }
    let mut digest = Sha256::new();
    if io::copy(&mut file.take(integrity.size + 1), &mut digest)? != integrity.size
        || format!("{:x}", digest.finalize()) != integrity.sha256
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "JAR SHA-256 校验失败",
        ));
    }
    Ok(())
}

pub(crate) fn java_agent_argument(jar: &Path, api_url: &str) -> OsString {
    let mut argument = OsString::from("-javaagent:");
    argument.push(jar);
    argument.push("=");
    argument.push(api_url);
    argument
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: JarIntegrity<'static> = JarIntegrity {
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    #[test]
    fn installs_from_local_file_and_reuses_verified_cache() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("fixture.jar");
        fs::write(&source, b"abc").unwrap();
        let cached = ensure_jar_with(directory.path(), &FIXTURE, |url, file| {
            assert_eq!(url, "https://github.com/yushijinhun/authlib-injector/releases/download/v1.2.7/authlib-injector-1.2.7.jar");
            io::copy(&mut File::open(&source)?, file)?;
            Ok(())
        })
        .unwrap();
        assert!(cached.is_absolute());
        assert!(cached.ends_with("authlib-injector/authlib-injector-1.2.7.jar"));
        assert_eq!(fs::read(&cached).unwrap(), b"abc");
        let reused = ensure_jar_with(directory.path(), &FIXTURE, |_, _| panic!("cache hit"));
        assert_eq!(reused.unwrap(), cached);
    }

    #[test]
    fn missing_jar_reports_download_error_without_publishing_partial_file() {
        let directory = tempfile::tempdir().unwrap();
        let error = ensure_jar_with(directory.path(), &FIXTURE, |_, file| {
            file.write_all(b"a")?;
            Err(io::Error::new(io::ErrorKind::TimedOut, "mock timeout"))
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("mock timeout"));
        assert!(error.contains("检查网络"));
        assert!(error.contains("手动放置"));
        let cache_dir = directory.path().join("authlib-injector");
        assert!(fs::read_dir(cache_dir).unwrap().next().is_none());
    }

    #[test]
    fn rejects_bad_digest_and_repairs_corrupt_cache_only_after_verification() {
        let directory = tempfile::tempdir().unwrap();
        let cache_dir = directory.path().join("authlib-injector");
        fs::create_dir(&cache_dir).unwrap();
        let jar = cache_dir.join("authlib-injector-1.2.7.jar");
        fs::write(&jar, b"old").unwrap();
        let error = ensure_jar_with(directory.path(), &FIXTURE, |_, file| file.write_all(b"bad"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("SHA-256"));
        assert_eq!(fs::read(&jar).unwrap(), b"old");
        let error = ensure_jar_with(directory.path(), &FIXTURE, |_, file| {
            file.write_all(b"abcd")
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("文件大小"));
        assert_eq!(fs::read(&jar).unwrap(), b"old");
        ensure_jar_with(directory.path(), &FIXTURE, |_, file| file.write_all(b"abc")).unwrap();
        assert_eq!(fs::read(&jar).unwrap(), b"abc");
        assert_eq!(fs::read_dir(cache_dir).unwrap().count(), 1);
    }
}
