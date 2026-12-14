use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::Path,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::Error;
use crate::model::AccountInfo;

use crate::core::{external_auth::normalized_public_root, game_launch::offline_profile};

const FILE_NAME: &str = "accounts.json";
const LEGACY_FILE_NAME: &str = "microsoft-accounts.json";
const PREFIX: &str = "microsoft:";
const SERVICE: &str = "com.mcug.launcher.microsoft";

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct AccountRecord {
    pub id: String,
    pub kind: String,
    pub player: String,
    pub uuid: String,
    #[serde(default, rename = "sourceId", skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, rename = "apiUrl", skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
}

impl AccountRecord {
    pub fn offline(player: &str) -> io::Result<Self> {
        let profile = offline_profile(player)?;
        Ok(Self {
            id: format!("offline:{}", profile.uuid),
            kind: "offline".into(),
            player: profile.name,
            uuid: profile.uuid,
            source_id: None,
            api_url: None,
        })
    }

    pub(super) fn new(uuid: String, player: String) -> Result<Self, Error> {
        if uuid.len() != 32
            || !uuid.bytes().all(|byte| byte.is_ascii_hexdigit())
            || player.is_empty()
        {
            return Err(Error::invalid_response("Minecraft 角色"));
        }
        let uuid = uuid.to_ascii_lowercase();
        Ok(Self {
            id: format!("{PREFIX}{uuid}"),
            kind: "microsoft".into(),
            player,
            uuid,
            source_id: None,
            api_url: None,
        })
    }

    pub fn external(
        source_id: &str,
        uuid: &str,
        player: &str,
        api_url: Option<&str>,
    ) -> Result<Self, Error> {
        if source_id.len() != 64
            || !source_id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || player.trim().is_empty()
        {
            return Err(Error::invalid_response("external profile"));
        }
        let uuid = uuid::Uuid::parse_str(uuid)
            .map_err(|_| Error::invalid_response("external profile"))?
            .simple()
            .to_string();
        Ok(Self {
            id: format!("external:{source_id}:{uuid}"),
            kind: "external".into(),
            player: player.into(),
            uuid,
            source_id: Some(source_id.into()),
            api_url: api_url.map(str::to_owned),
        })
    }

    pub fn info(&self) -> AccountInfo {
        AccountInfo {
            id: self.id.clone(),
            kind: self.kind.clone(),
            player: self.player.clone(),
            status: "ready".into(),
        }
    }
}

pub(crate) fn source_id(api_url: &str) -> String {
    // Callers validate the public URL separately before using its source ID.
    let normalized = normalized_public_root(api_url);
    format!(
        "{:x}",
        Sha256::digest(normalized.as_deref().unwrap_or(api_url))
    )
}

pub(crate) fn uuid(account: &AccountInfo) -> Result<&str, Error> {
    account
        .id
        .strip_prefix(PREFIX)
        .ok_or_else(|| Error::auth("请先登录微软账号。"))
}

pub(crate) fn load_accounts(directory: &Path) -> io::Result<Vec<AccountRecord>> {
    read_accounts(directory.join(FILE_NAME)).map(|records| records.unwrap_or_default())
}

pub(crate) fn initialize_accounts(
    directory: &Path,
) -> io::Result<(Vec<AccountRecord>, Option<String>)> {
    let current = read_accounts(directory.join(FILE_NAME))?;
    let missing = current.is_none();
    let mut records = match current {
        Some(records) => records,
        None => read_accounts(directory.join(LEGACY_FILE_NAME))?.unwrap_or_default(),
    };
    let mut created_default_id = None;
    if !records.iter().any(|record| record.kind == "offline") {
        let account = AccountRecord::offline("LocalPlayer")?;
        created_default_id = Some(account.id.clone());
        records.insert(0, account);
    }
    if missing || created_default_id.is_some() {
        AccountsWrite::stage(directory, &records)
            .and_then(|staged| staged.commit(directory))
            .map_err(|error| io::Error::other(error.message))?;
    }
    Ok((records, created_default_id))
}

fn read_accounts(path: std::path::PathBuf) -> io::Result<Option<Vec<AccountRecord>>> {
    match fs::read(path) {
        Ok(bytes) => {
            let records: Vec<AccountRecord> = serde_json::from_slice(&bytes)?;
            let mut ids = std::collections::HashSet::new();
            for record in &records {
                let expected = if record.kind == "offline" {
                    AccountRecord::offline(&record.player)
                        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
                } else if record.kind == "external" {
                    AccountRecord::external(
                        record.source_id.as_deref().unwrap_or_default(),
                        &record.uuid,
                        &record.player,
                        record.api_url.as_deref(),
                    )
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.message))?
                } else {
                    AccountRecord::new(record.uuid.clone(), record.player.clone()).map_err(
                        |error| io::Error::new(io::ErrorKind::InvalidData, error.message),
                    )?
                };
                if expected.id != record.id
                    || expected.uuid != record.uuid
                    || expected.kind != record.kind
                    || !ids.insert(&record.id)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "账号列表存在无效或重复记录。",
                    ));
                }
            }
            Ok(Some(records))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) struct AccountsWrite(tempfile::NamedTempFile);

impl AccountsWrite {
    pub fn stage(directory: &Path, accounts: &[AccountRecord]) -> Result<Self, Error> {
        fn write(
            directory: &Path,
            accounts: &[AccountRecord],
        ) -> io::Result<tempfile::NamedTempFile> {
            let mut file = tempfile::NamedTempFile::new_in(directory)?;
            serde_json::to_writer_pretty(&mut file, accounts)?;
            writeln!(file)?;
            file.as_file().sync_all()?;
            Ok(file)
        }

        write(directory, accounts)
            .map(Self)
            .map_err(|_| Error::storage("无法写入账号列表。"))
    }

    pub fn commit(self, directory: &Path) -> Result<(), Error> {
        self.0
            .persist(directory.join(FILE_NAME))
            .map(|_| ())
            .map_err(|_| Error::storage("无法替换账号列表。"))
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct MinecraftToken {
    pub access_token: String,
    expires_at: u64,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl MinecraftToken {
    pub fn new(access_token: String, expires_in: u64) -> Result<Self, Error> {
        if access_token.is_empty() || expires_in == 0 {
            return Err(Error::invalid_response("Minecraft 令牌"));
        }
        Ok(Self {
            access_token,
            expires_at: now().saturating_add(expires_in),
        })
    }

    pub fn is_valid(&self) -> bool {
        now() < self.expires_at
    }
}

pub(crate) struct CredentialStore {
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    directory: std::path::PathBuf,
}

impl CredentialStore {
    pub fn new(directory: &Path) -> Self {
        Self {
            locks: Mutex::default(),
            directory: directory
                .canonicalize()
                .unwrap_or_else(|_| directory.to_owned()),
        }
    }

    pub fn with_account<T>(&self, id: &str, operation: impl FnOnce() -> T) -> T {
        let lock = self
            .locks
            .lock()
            .unwrap()
            .entry(id.into())
            .or_default()
            .clone();
        let _guard = lock.lock().unwrap();
        operation()
    }

    fn entry(&self, id: &str, kind: &str) -> Result<keyring::Entry, Error> {
        let directory = Sha256::digest(self.directory.as_os_str().as_encoded_bytes());
        keyring::Entry::new(SERVICE, &format!("{directory:x}:{id}:{kind}"))
            .map_err(|_| keyring_error())
    }

    fn read(&self, id: &str, kind: &str) -> Result<Option<Vec<u8>>, Error> {
        match self.entry(id, kind)?.get_secret() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(keyring_error()),
        }
    }

    pub(crate) fn read_external(&self, id: &str) -> Result<Option<Vec<u8>>, Error> {
        self.read(id, "external")
    }

    pub(super) fn read_minecraft(&self, id: &str) -> Result<Option<MinecraftToken>, Error> {
        self.read(id, "minecraft")?
            .map(|secret| {
                serde_json::from_slice(&secret)
                    .map_err(|_| Error::auth("Minecraft 凭据无效，请重新登录。"))
            })
            .transpose()
    }

    pub(super) fn read_refresh(&self, id: &str) -> Result<String, Error> {
        let secret = self
            .read(id, "refresh")?
            .ok_or_else(|| Error::auth("找不到微软登录凭据，请重新登录。"))?;
        String::from_utf8(secret).map_err(|_| Error::auth("微软登录凭据无效，请重新登录。"))
    }

    pub(super) fn write_minecraft(&self, id: &str, token: &MinecraftToken) -> Result<(), Error> {
        let value = serde_json::to_vec(token).map_err(|_| keyring_error())?;
        self.entry(id, "minecraft")?
            .set_secret(&value)
            .map_err(|_| keyring_error())
    }

    pub(super) fn write_refresh(&self, id: &str, token: &str) -> Result<(), Error> {
        self.entry(id, "refresh")?
            .set_secret(token.as_bytes())
            .map_err(|_| keyring_error())
    }

    pub fn forget(
        &self,
        id: &str,
        commit: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        let refresh = self.read(id, "refresh")?;
        self.delete(id)?;
        if let Err(error) = commit() {
            // The cached Minecraft token can be recreated on the next launch.
            if let Some(refresh) = refresh {
                self.entry(id, "refresh")?
                    .set_secret(&refresh)
                    .map_err(|_| {
                        Error::storage("账号列表保存失败，且无法恢复微软凭据，请重新登录。")
                    })?;
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn update_external(
        &self,
        id: &str,
        secret: Option<&[u8]>,
        commit: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        let entry = self.entry(id, "external")?;
        let previous = self.read_external(id)?;
        let write = |value: Option<&[u8]>| match value {
            Some(secret) => entry.set_secret(secret).map_err(|_| keyring_error()),
            None => match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err(keyring_error()),
            },
        };
        write(secret)?;
        if let Err(error) = commit() {
            write(previous.as_deref())?;
            return Err(error);
        }
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<(), Error> {
        for kind in ["minecraft", "refresh"] {
            match self.entry(id, kind)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(_) => return Err(keyring_error()),
            }
        }
        Ok(())
    }
}

fn keyring_error() -> Error {
    Error::storage("无法访问系统凭据库，请检查凭据服务是否可用且已解锁。")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_json_round_trips_without_credentials() {
        let directory = tempfile::tempdir().unwrap();
        let record = AccountRecord::new("a".repeat(32), "Player".into()).unwrap();
        assert!(load_accounts(directory.path()).unwrap().is_empty());
        AccountsWrite::stage(directory.path(), std::slice::from_ref(&record))
            .unwrap()
            .commit(directory.path())
            .unwrap();
        assert_eq!(load_accounts(directory.path()).unwrap()[0].id, record.id);
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.path().join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(json[0].as_object().unwrap().len(), 4);
    }

    #[test]
    fn token_is_valid_until_server_expiry() {
        let mut token = MinecraftToken::new("token".into(), 10).unwrap();
        assert!(token.is_valid());
        token.expires_at = now();
        assert!(!token.is_valid());
    }
}
