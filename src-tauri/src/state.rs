use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::{
    commands::{mod_download::ModDownloadState, modrinth_pack::PackPlan},
    core::microsoft::{
        self,
        store::{self, AccountRecord, AccountsWrite, CredentialStore},
    },
    core::{avatar::AvatarCache, java_runtime::JavaCache, mod_sources::mcmod::CatalogCache},
    launcher_config::LauncherConfig,
    local_instances,
    model::{ApiError, AvatarInfo},
    runtime::{Data, StateResource},
};

/// 后端运行时状态和启动器设置的保存位置。
pub struct Backend {
    pub data: Mutex<Data>,
    maintenance: Mutex<()>,
    pub(crate) avatar_cache: AvatarCache,
    pub(crate) java_cache: Arc<JavaCache>,
    pub(crate) mod_downloads: Mutex<ModDownloadState>,
    pub(crate) mod_catalog: tauri::async_runtime::Mutex<CatalogCache>,
    pub(crate) pack_plans: Mutex<HashMap<String, PackPlan>>,
    pub(crate) login_sessions: Mutex<HashMap<String, crate::commands::accounts::LoginSession>>,
    pub(crate) credentials: CredentialStore,
    config_dir: PathBuf,
}

fn load_list<T: serde::de::DeserializeOwned>(dir: &Path, name: &str) -> io::Result<Vec<T>> {
    match std::fs::File::open(dir.join(name)) {
        Ok(file) => serde_json::from_reader(file)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{name}: {e}"))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

impl Backend {
    // 先取得维护锁，再取 data。大文件复制期间仍允许前端查询状态。
    pub(crate) fn begin_file_change(&self) -> Result<std::sync::MutexGuard<'_, ()>, ApiError> {
        self.maintenance.try_lock().map_err(|_| ApiError {
            code: "BUSY".into(),
            message: "正在维护本地文件，请稍后重试。".into(),
            retryable: true,
            field_errors: Default::default(),
        })
    }

    pub(crate) fn save_list<T: serde::Serialize>(
        &self,
        name: &str,
        items: &[T],
    ) -> Result<(), ApiError> {
        let write = || -> io::Result<()> {
            let mut tmp = tempfile::NamedTempFile::new_in(&self.config_dir)?;
            serde_json::to_writer_pretty(&mut tmp, items)?;
            tmp.as_file().sync_all()?;
            tmp.persist(self.config_dir.join(name))
                .map_err(|e| e.error)?;
            Ok(())
        };
        write().map_err(|e| ApiError {
            code: "IO_ERROR".into(),
            message: format!("无法保存 {name}：{e}"),
            retryable: true,
            field_errors: Default::default(),
        })
    }

    pub(crate) fn open(
        config_dir: PathBuf,
        default_game_root: impl FnOnce() -> io::Result<PathBuf>,
    ) -> io::Result<Self> {
        let mut config = LauncherConfig::load_or_create(&config_dir, default_game_root)?;
        let mut data = Data::new();
        data.names = crate::launch_options::names(&config_dir);
        data.log("启动器初始化，正在读取本地配置。");
        data.state.servers = load_list(&config_dir, "servers.json")?;
        data.state.favorites = load_list(&config_dir, "bookmarks.json")?;
        data.community.recommendations = load_list(&config_dir, "recommendations.json")?;
        let (accounts, created_default_id) = store::initialize_accounts(&config_dir)?;
        data.state.accounts = accounts.iter().map(AccountRecord::info).collect();
        let catalog = local_instances::scan(Path::new(config.root())).unwrap_or_else(|error| {
            eprintln!("[mcugl] 无法读取游戏目录 {}：{error}", config.root());
            local_instances::empty_catalog()
        });
        let previous_instance = config.selected_instance_id.clone();
        let previous_account = config.active_account_id.clone();
        config.retain_instance_selection(&catalog);
        // A freshly seeded default cannot satisfy a stale selection for a deleted account.
        if config.active_account_id == created_default_id {
            config.active_account_id = None;
        }
        if config.active_account_id.as_deref() == Some("account-demo-offline") {
            config.active_account_id = data
                .state
                .accounts
                .iter()
                .find(|account| account.kind == "offline" && account.player == "LocalPlayer")
                .map(|account| account.id.clone());
        }
        config.active_account_id = config
            .active_account_id
            .filter(|id| data.state.accounts.iter().any(|account| &account.id == id));
        if (config.selected_instance_id != previous_instance
            || config.active_account_id != previous_account)
            && let Err(error) = config.save(&config_dir)
        {
            eprintln!("[mcugl] 无法清除已失效的选择：{error}");
        }
        data.state.active_account_id = config.active_account_id.clone();
        data.state.config = config;
        data.state.has_community_key = data
            .state
            .config
            .community_key
            .as_deref()
            .is_some_and(|key| !key.is_empty());
        data.state.has_admin_key = data
            .state
            .config
            .admin_key
            .as_deref()
            .is_some_and(|key| !key.is_empty());
        data.replace_instance_catalog(catalog);
        Ok(Self {
            data: Mutex::new(data),
            maintenance: Mutex::new(()),
            avatar_cache: AvatarCache::default(),
            java_cache: Arc::new(JavaCache::default()),
            mod_downloads: Mutex::default(),
            mod_catalog: tauri::async_runtime::Mutex::default(),
            pack_plans: Mutex::default(),
            login_sessions: Mutex::default(),
            credentials: CredentialStore::new(&config_dir),
            config_dir,
        })
    }

    pub(crate) fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// 解析当前激活账号的头像。
    ///
    /// 只在 `data` 锁内提取账号与皮肤路径快照，随后的磁盘 IO 与 base64 编码
    /// 全部在 `data` 锁外完成，并复用 `AvatarCache` 避免重复读盘。
    pub(crate) fn resolve_current_avatar(&self) -> AvatarInfo {
        self.resolve_avatar(None, false)
    }

    pub(crate) fn resolve_avatar(
        &self,
        target_account_id: Option<&str>,
        force_refresh: bool,
    ) -> AvatarInfo {
        let (account_id, player, kind, offline_skin) = {
            let data = self.data.lock().unwrap();
            let lookup_id = target_account_id.or(data.state.active_account_id.as_deref());
            let account = lookup_id
                .and_then(|id| data.state.accounts.iter().find(|account| account.id == id));
            let (account_id, player, kind) = match account {
                Some(account) => (
                    Some(account.id.clone()),
                    account.player.clone(),
                    account.kind.clone(),
                ),
                None => (None, String::new(), "offline".into()),
            };
            (
                account_id,
                player,
                kind,
                data.state.config.offline_skin.clone(),
            )
        };
        self.avatar_cache.resolve_with_account(
            &player,
            &kind,
            account_id.as_deref(),
            offline_skin.as_deref(),
            Some(&self.config_dir),
            force_refresh,
        )
    }

    pub(crate) fn resolve_cape(
        &self,
        account_id: Option<&str>,
        refresh: bool,
    ) -> Result<Option<String>, ApiError> {
        let (account, revision) = {
            let data = self.data.lock().unwrap();
            let id = account_id.or(data.state.active_account_id.as_deref());
            let account = data
                .state
                .accounts
                .iter()
                .find(|account| Some(account.id.as_str()) == id)
                .ok_or_else(cape_account_not_found)?;
            if account.kind != "microsoft" {
                return Ok(None);
            }
            if !refresh {
                if data.state.active_account_id.as_deref() == id && !data.state.cape.is_empty() {
                    return Ok(Some(data.state.cape.clone()));
                }
                if let Some(cape) = data.capes.get(&account.id) {
                    return Ok(cape.clone());
                }
            }
            (account.clone(), data.revisions.accounts)
        };

        if !refresh && let Some(cape) = self.avatar_cache.cached_cape(&account.id) {
            return Ok(Some(cape));
        }
        let fetched = microsoft::fetch_cape(&self.credentials, &account);
        let mut data = self.data.lock().unwrap();
        if !data.state.accounts.iter().any(|item| item.id == account.id) {
            return Err(cape_account_not_found());
        }
        let cape = fetched.map_err(|error| ApiError::from(&error))?;
        if data.revisions.accounts == revision {
            if data.state.active_account_id.as_deref() == Some(account.id.as_str()) {
                data.state.cape = cape.clone().unwrap_or_default();
            }
            data.capes.insert(account.id, cape.clone());
        }
        Ok(cape)
    }

    pub(crate) fn save_config(
        &self,
        data: &mut Data,
        config: LauncherConfig,
        expected_revision: u64,
    ) -> Result<(), ApiError> {
        data.ensure_settings_revision(expected_revision)?;
        self.write_config(data, config)?;
        data.touch(StateResource::Settings);
        Ok(())
    }

    pub(crate) fn select_instance(
        &self,
        data: &mut Data,
        instance_id: &str,
    ) -> Result<(), ApiError> {
        if !data
            .state
            .instances
            .iter()
            .any(|item| item.id == instance_id)
        {
            return Err(ApiError {
                code: "NOT_FOUND".into(),
                message: "实例不存在。".into(),
                retryable: false,
                field_errors: Default::default(),
            });
        }
        let mut config = data.state.config.clone();
        config.selected_instance_id = Some(instance_id.into());
        self.write_config(data, config)?;
        data.state.selected_instance_id = Some(instance_id.into());
        data.touch(StateResource::Overview);
        Ok(())
    }

    pub(crate) fn select_account(&self, data: &mut Data, account_id: &str) -> Result<(), ApiError> {
        if !data
            .state
            .accounts
            .iter()
            .any(|account| account.id == account_id)
        {
            return Err(ApiError {
                code: "NOT_FOUND".into(),
                message: "账号不存在。".into(),
                retryable: false,
                field_errors: Default::default(),
            });
        }
        let mut config = data.state.config.clone();
        config.active_account_id = Some(account_id.into());
        self.write_config(data, config)?;
        data.state.active_account_id = Some(account_id.into());
        data.state.cape = data
            .capes
            .get(account_id)
            .cloned()
            .flatten()
            .unwrap_or_default();
        data.touch(StateResource::Overview);
        data.touch(StateResource::Accounts);
        Ok(())
    }

    // Called under the credential lock for this account.
    pub(crate) fn save_microsoft_account(
        &self,
        login: microsoft::Login,
    ) -> Result<String, ApiError> {
        let id = login.account.id.clone();
        let mut data = self.data.lock().unwrap();
        let mut records = self.account_records()?;
        let existing = records.iter().position(|record| record.id == id);
        if let Some(index) = existing {
            records[index] = login.account.clone();
        } else {
            records.push(login.account.clone());
        }
        let staged = AccountsWrite::stage(&self.config_dir, &records)
            .map_err(|error| ApiError::from(&error))?;
        let saved = login
            .save_credentials(&self.credentials)
            .and_then(|()| staged.commit(&self.config_dir));
        if let Err(error) = saved {
            if existing.is_none() {
                let _ = self.credentials.delete(&id);
            }
            return Err((&error).into());
        }
        data.capes.remove(&id);
        if data.state.active_account_id.as_deref() == Some(id.as_str()) {
            data.state.cape.clear();
        }
        let info = login.account.info();
        if let Some(account) = data
            .state
            .accounts
            .iter_mut()
            .find(|account| account.id == id)
        {
            *account = info;
        } else {
            data.state.accounts.push(info);
        }
        data.touch(StateResource::Accounts);
        Ok(id)
    }

    pub(crate) fn save_external_account(
        &self,
        record: AccountRecord,
        tokens: &crate::core::external_auth::Tokens,
    ) -> Result<String, ApiError> {
        let secret = serde_json::to_vec(tokens)
            .map_err(|_| ApiError::from(&microsoft::Error::storage("无法编码外置登录凭据。")))?;
        let id = record.id.clone();
        self.credentials.with_account(&id, || {
            self.persist_external_account(record, |staged| {
                self.credentials
                    .update_external(&id, Some(&secret), || staged.commit(&self.config_dir))
            })
        })?;
        Ok(id)
    }

    pub(crate) fn persist_external_account(
        &self,
        record: AccountRecord,
        commit: impl FnOnce(AccountsWrite) -> Result<(), microsoft::Error>,
    ) -> Result<(), ApiError> {
        let mut data = self.data.lock().unwrap();
        let mut records = self.account_records()?;
        records.retain(|existing| existing.id != record.id);
        let info = record.info();
        records.push(record);
        let staged = AccountsWrite::stage(&self.config_dir, &records)
            .map_err(|error| ApiError::from(&error))?;
        commit(staged).map_err(|error| ApiError::from(&error))?;
        if let Some(account) = data
            .state
            .accounts
            .iter_mut()
            .find(|account| account.id == info.id)
        {
            *account = info;
        } else {
            data.state.accounts.push(info);
        }
        data.touch(StateResource::Accounts);
        Ok(())
    }

    pub(crate) fn account_records(&self) -> Result<Vec<AccountRecord>, ApiError> {
        store::load_accounts(&self.config_dir)
            .map_err(|_| (&microsoft::Error::storage("无法读取账号列表。")).into())
    }

    pub(crate) fn add_offline_account(
        &self,
        data: &mut Data,
        player: &str,
    ) -> Result<String, ApiError> {
        let record = AccountRecord::offline(player).map_err(|error| {
            ApiError::validation("离线用户名无效。", "player", error.to_string())
        })?;
        let mut records = self.account_records()?;
        if records
            .iter()
            .any(|existing| existing.player == record.player || existing.uuid == record.uuid)
        {
            return Err(ApiError {
                code: "CONFLICT".into(),
                message: "已存在同名或同 UUID 的账号。".into(),
                retryable: false,
                field_errors: Default::default(),
            });
        }
        let info = record.info();
        records.push(record);
        AccountsWrite::stage(&self.config_dir, &records)
            .and_then(|staged| staged.commit(&self.config_dir))
            .map_err(|error| ApiError::from(&error))?;
        let id = info.id.clone();
        data.state.accounts.push(info);
        data.touch(StateResource::Accounts);
        Ok(id)
    }

    // Called under the credential lock for this account.
    pub(crate) fn forget_account(&self, data: &mut Data, account_id: &str) -> Result<(), ApiError> {
        let account = data
            .state
            .accounts
            .iter()
            .find(|account| account.id == account_id)
            .ok_or_else(|| ApiError {
                code: "NOT_FOUND".into(),
                message: "可移除的账号不存在。".into(),
                retryable: false,
                field_errors: Default::default(),
            })?;
        let microsoft = account.kind == "microsoft";
        let offline = account.kind == "offline";
        let external = account.kind == "external";
        let persisted = microsoft || offline || external;
        let is_active = data.state.active_account_id.as_deref() == Some(account_id);
        if persisted {
            let mut records = self.account_records()?;
            records.retain(|record| record.id != account_id);
            let staged = AccountsWrite::stage(&self.config_dir, &records)
                .map_err(|error| ApiError::from(&error))?;
            let commit = || staged.commit(&self.config_dir);
            if microsoft {
                self.credentials.forget(account_id, commit)
            } else if external {
                self.credentials.update_external(account_id, None, commit)
            } else {
                commit()
            }
            .map_err(|error| ApiError::from(&error))?;
        }
        if is_active || offline {
            let mut config = data.state.config.clone();
            if is_active {
                config.active_account_id = None;
            }
            if offline {
                let has_other_offline = data
                    .state
                    .accounts
                    .iter()
                    .any(|item| item.kind == "offline" && item.id != account_id);
                if !has_other_offline {
                    config.offline_skin = None;
                    self.avatar_cache.clear();
                }
            }
            if let Err(error) = self.write_config(data, config) {
                if !persisted {
                    return Err(error);
                }
                // The account is already gone. Startup will discard the stale selection.
                eprintln!("[mcugl] {}", error.message);
                data.state.config.active_account_id = None;
            }
            if is_active {
                data.state.active_account_id = None;
                data.state.cape.clear();
            }
        }
        data.state
            .accounts
            .retain(|account| account.id != account_id);
        data.capes.remove(account_id);
        data.touch(StateResource::Overview);
        data.touch(StateResource::Accounts);
        Ok(())
    }

    pub(crate) fn write_config(
        &self,
        data: &mut Data,
        config: LauncherConfig,
    ) -> Result<(), ApiError> {
        config.save(&self.config_dir).map_err(|error| ApiError {
            code: "IO_ERROR".into(),
            message: format!(
                "无法保存启动器配置（{}）：{error}",
                self.config_dir.display()
            ),
            retryable: true,
            field_errors: Default::default(),
        })?;
        data.state.config = config;
        Ok(())
    }
}

fn cape_account_not_found() -> ApiError {
    ApiError {
        code: "NOT_FOUND".into(),
        message: "指定账号或当前账号不存在。".into(),
        retryable: false,
        field_errors: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher_config::FILE_NAME;
    use std::fs;

    #[test]
    fn read_cape_for_offline_and_missing_accounts() {
        let temp = tempfile::TempDir::new().unwrap();
        let backend =
            Backend::open(temp.path().join("data"), || Ok(temp.path().join("game"))).unwrap();
        let offline = {
            let mut data = backend.data.lock().unwrap();
            let id = data
                .state
                .accounts
                .iter()
                .find(|account| account.kind == "offline")
                .unwrap()
                .id
                .clone();
            backend.select_account(&mut data, &id).unwrap();
            id
        };
        assert_eq!(backend.resolve_cape(None, false).unwrap(), None);
        assert_eq!(backend.resolve_cape(Some(&offline), true).unwrap(), None);
        let error = backend.resolve_cape(Some("missing"), false).unwrap_err();
        assert_eq!(error.code, "NOT_FOUND");
        assert!(!error.retryable);
        backend.data.lock().unwrap().state.active_account_id = None;
        assert_eq!(
            backend.resolve_cape(None, false).unwrap_err().code,
            "NOT_FOUND"
        );
    }

    #[test]
    fn local_lists_survive_restart_and_corruption_is_preserved() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("config");
        let open = || Backend::open(dir.clone(), || Ok(temp.path().join("game")));
        let backend = open().unwrap();
        backend
            .save_list(
                "servers.json",
                &[crate::model::SavedServerInfo {
                    id: "s".into(),
                    name: "Local".into(),
                    address: "localhost".into(),
                    instance_id: None,
                }],
            )
            .unwrap();
        backend
            .save_list(
                "bookmarks.json",
                &[crate::model::FavoriteInfo {
                    id: "b".into(),
                    kind: "mod".into(),
                    name: "Local".into(),
                    description: String::new(),
                }],
            )
            .unwrap();
        let restored = open().unwrap();
        let data = restored.data.lock().unwrap();
        assert_eq!(data.state.servers[0].id, "s");
        assert_eq!(data.state.favorites[0].id, "b");
        let file = dir.join("servers.json");
        std::fs::write(&file, "{").unwrap();
        assert!(open().is_err());
        assert_eq!(std::fs::read_to_string(file).unwrap(), "{");
    }

    #[test]
    fn desktop_starts_without_sample_resources() {
        let temp = tempfile::tempdir().unwrap();
        let config_dir = temp.path().join("app-data");
        let root = temp.path().join(".minecraft");
        let backend = Backend::open(config_dir, || Ok(root)).unwrap();
        let data = backend.data.lock().unwrap();
        assert!(data.tasks.is_empty() && data.games.is_empty());
        assert!(data.state.servers.is_empty() && data.state.favorites.is_empty());
        assert!(data.community.announcements.is_empty());
        assert!(data.community.recommendations.is_empty());
        assert!(data.community.quotes.is_empty());
        assert!(data.state.default_data_sources.servers.is_empty());
    }

    #[test]
    fn migrates_legacy_root_to_the_first_list_entry() {
        let temp = tempfile::tempdir().unwrap();
        let config_path = temp.path().join(FILE_NAME);
        let mut legacy = serde_json::to_value(LauncherConfig::default()).unwrap();
        legacy["root"] = serde_json::json!("/game/active");
        legacy["gameRoots"] = serde_json::json!(["/game/other", "/game/active"]);
        fs::write(&config_path, serde_json::to_vec(&legacy).unwrap()).unwrap();

        let backend =
            Backend::open(temp.path().to_path_buf(), || panic!("existing config")).unwrap();
        let data = backend.data.lock().unwrap();
        assert_eq!(data.state.config.root(), "/game/active");
        let config: serde_json::Value =
            serde_json::from_slice(&fs::read(config_path).unwrap()).unwrap();
        assert_eq!(
            config["gameRoots"],
            serde_json::json!(["/game/active", "/game/other"])
        );
        assert!(config.get("root").is_none());
    }

    #[test]
    fn creates_config_and_restores_saved_settings_on_restart() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("app-data");
        let root = temp.path().join(".minecraft");
        let new_root = temp.path().join("other-game-dir");
        let backend = Backend::open(directory.clone(), || Ok(root.clone())).unwrap();
        assert!(directory.join(FILE_NAME).is_file());
        assert!(!root.exists());

        {
            let mut data = backend.data.lock().unwrap();
            assert_eq!(data.state.config.game_roots, vec![root.to_str().unwrap()]);
            let revision = data.revisions.settings;
            let mut config = data.state.config.clone();
            config.select_root(new_root.to_str().unwrap().into());
            config.ram = 4096;
            backend.save_config(&mut data, config, revision).unwrap();
            assert_eq!(data.revisions.settings, revision + 1);
        }
        drop(backend);

        let backend =
            Backend::open(directory, || panic!("saved config should take precedence")).unwrap();
        let data = backend.data.lock().unwrap();
        assert_eq!(data.state.config.ram, 4096);
        assert_eq!(data.state.config.root(), new_root.to_str().unwrap());
        assert_eq!(data.state.config.game_roots.len(), 2);
    }

    #[test]
    fn restores_instance_and_account_selected_through_backend() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("game");
        let instance = root.join("versions").join("test");
        fs::create_dir_all(&instance).unwrap();
        fs::write(instance.join("test.json"), br#"{"id":"test"}"#).unwrap();
        let directory = temp.path().join("config");
        let backend = Backend::open(directory.clone(), || Ok(root)).unwrap();
        let account = AccountRecord::offline("LocalPlayer").unwrap();
        let account_id = account.id.as_str();
        let instance_id = {
            let mut data = backend.data.lock().unwrap();
            let instance_id = data.state.instances[0].id.clone();
            let revision = data.revisions.settings;
            backend.select_instance(&mut data, &instance_id).unwrap();
            backend.select_account(&mut data, account_id).unwrap();
            assert_eq!(data.revisions.settings, revision);
            instance_id
        };
        drop(backend);

        let backend = Backend::open(directory.clone(), || panic!("existing config")).unwrap();
        let mut data = backend.data.lock().unwrap();
        assert_eq!(
            data.state.selected_instance_id.as_deref(),
            Some(instance_id.as_str())
        );
        assert_eq!(data.state.active_account_id.as_deref(), Some(account_id));

        fs::remove_file(instance.join("test.json")).unwrap();
        let mut config = data.state.config.clone();
        config.active_account_id = Some("missing".into());
        let revision = data.revisions.settings;
        backend.save_config(&mut data, config, revision).unwrap();
        drop(data);
        drop(backend);

        let backend = Backend::open(directory.clone(), || panic!("existing config")).unwrap();
        let data = backend.data.lock().unwrap();
        assert_eq!(data.state.selected_instance_id, None);
        assert_eq!(data.state.active_account_id, None);
        let saved =
            LauncherConfig::load_or_create(&directory, || panic!("existing config")).unwrap();
        assert_eq!(saved.selected_instance_id, None);
        assert_eq!(saved.active_account_id, None);
    }

    #[test]
    fn loads_legacy_config_without_selection_fields() {
        let temp = tempfile::TempDir::new().unwrap();
        let mut legacy = serde_json::to_value(LauncherConfig::default()).unwrap();
        let object = legacy.as_object_mut().unwrap();
        object.remove("selectedInstanceId");
        object.remove("activeAccountId");
        fs::write(
            temp.path().join(FILE_NAME),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();

        let backend =
            Backend::open(temp.path().to_path_buf(), || panic!("existing config")).unwrap();
        let data = backend.data.lock().unwrap();
        assert_eq!(data.state.selected_instance_id, None);
        assert_eq!(data.state.active_account_id, None);
    }

    #[test]
    fn forgetting_active_account_clears_saved_selection() {
        let temp = tempfile::TempDir::new().unwrap();
        let directory = temp.path().join("config");
        let backend = Backend::open(directory.clone(), || Ok(temp.path().join("game"))).unwrap();
        let expected = AccountRecord::offline("Test").unwrap();
        let account_id = expected.id.as_str();
        let mut data = backend.data.lock().unwrap();
        assert_eq!(
            backend.add_offline_account(&mut data, "Test").unwrap(),
            account_id
        );
        assert_eq!(
            backend
                .select_account(&mut data, "missing")
                .unwrap_err()
                .code,
            "NOT_FOUND"
        );
        assert_eq!(
            backend
                .forget_account(&mut data, "missing")
                .unwrap_err()
                .code,
            "NOT_FOUND"
        );
        backend.select_account(&mut data, account_id).unwrap();
        backend.forget_account(&mut data, account_id).unwrap();
        assert!(
            !data
                .state
                .accounts
                .iter()
                .any(|account| account.id == account_id)
        );
        assert_eq!(data.state.active_account_id, None);
        assert!(
            store::load_accounts(&directory)
                .unwrap()
                .iter()
                .all(|record| record.id != account_id)
        );
        let saved_config: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join(FILE_NAME)).unwrap()).unwrap();
        assert!(saved_config["activeAccountId"].is_null());
        drop(data);
        drop(backend);

        let backend = Backend::open(directory, || panic!("existing config")).unwrap();
        let data = backend.data.lock().unwrap();
        assert_eq!(data.state.active_account_id, None);
        assert!(
            data.state
                .accounts
                .iter()
                .all(|account| account.id != account_id)
        );
    }

    #[test]
    fn offline_accounts_are_seeded_validated_and_restored() {
        let temp = tempfile::TempDir::new().unwrap();
        let directory = temp.path().join("config");
        let backend = Backend::open(directory.clone(), || Ok(temp.path().join("game"))).unwrap();
        let initial = store::load_accounts(&directory).unwrap();
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0].player, "LocalPlayer");
        assert_eq!(initial[0].kind, "offline");
        let mut data = backend.data.lock().unwrap();
        let id = backend.add_offline_account(&mut data, "Player_2").unwrap();
        assert_eq!(id, AccountRecord::offline("Player_2").unwrap().id);
        for invalid in ["", "bad-name", "中文", "12345678901234567", "Player_2\n"] {
            let error = backend.add_offline_account(&mut data, invalid).unwrap_err();
            assert_eq!(error.code, "VALIDATION_ERROR");
        }
        assert_eq!(
            backend
                .add_offline_account(&mut data, "Player_2")
                .unwrap_err()
                .code,
            "CONFLICT"
        );
        let records = store::load_accounts(&directory).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[1].id, id);
        drop(data);
        drop(backend);
        let backend = Backend::open(directory, || panic!("existing config")).unwrap();
        let data = backend.data.lock().unwrap();
        assert_eq!(data.state.accounts.len(), 2);
        assert_eq!(data.state.accounts[1].id, id);
    }

    #[test]
    fn deleting_the_last_offline_account_reseeds_on_next_open() {
        let temp = tempfile::TempDir::new().unwrap();
        let directory = temp.path().join("config");
        let backend = Backend::open(directory.clone(), || Ok(temp.path().join("game"))).unwrap();
        let mut data = backend.data.lock().unwrap();
        let id = data.state.accounts[0].id.clone();
        backend.select_account(&mut data, &id).unwrap();
        backend.forget_account(&mut data, &id).unwrap();
        assert!(store::load_accounts(&directory).unwrap().is_empty());
        assert!(data.state.accounts.is_empty());
        drop(data);
        drop(backend);

        let backend = Backend::open(directory, || panic!("existing config")).unwrap();
        let data = backend.data.lock().unwrap();
        assert_eq!(data.state.accounts[0].id, id);
        assert_eq!(data.state.active_account_id, None);
    }

    #[test]
    fn microsoft_account_and_saved_selection_are_restored() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("config");
        let backend = Backend::open(directory.clone(), || Ok(temp.path().join("game"))).unwrap();
        let uuid = "a".repeat(32);
        let id = format!("microsoft:{uuid}");
        let record = AccountRecord {
            id: id.clone(),
            kind: "microsoft".into(),
            player: "Player".into(),
            uuid,
            source_id: None,
            api_url: None,
        };
        fs::remove_file(directory.join("accounts.json")).unwrap();
        let legacy = directory.join("microsoft-accounts.json");
        fs::write(&legacy, serde_json::to_vec(&[record]).unwrap()).unwrap();
        let mut config = backend.data.lock().unwrap().state.config.clone();
        config.active_account_id = Some(id.clone());
        config.save(&directory).unwrap();
        drop(backend);

        let backend = Backend::open(directory.clone(), || panic!("existing config")).unwrap();
        assert!(legacy.exists());
        let records = store::load_accounts(&directory).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].player, "LocalPlayer");
        assert_eq!(records[1].id, id);
        let data = backend.data.lock().unwrap();
        assert_eq!(data.state.active_account_id.as_deref(), Some(id.as_str()));
        assert_eq!(
            data.state
                .accounts
                .iter()
                .filter(|account| account.kind == "microsoft")
                .count(),
            1
        );
        assert!(
            data.state
                .accounts
                .iter()
                .any(|account| account.id == id && account.player == "Player")
        );
    }

    #[test]
    fn malformed_config_is_preserved() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(FILE_NAME);
        fs::write(&path, b"{ malformed").unwrap();

        let error = Backend::open(directory.path().to_path_buf(), || {
            panic!("malformed config must not be treated as missing")
        })
        .err()
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(&path).unwrap(), b"{ malformed");
    }

    #[test]
    fn save_failure_leaves_settings_and_revision_unchanged() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("app-data");
        let backend = Backend::open(directory.clone(), || Ok(temp.path().join("game"))).unwrap();
        fs::rename(&directory, temp.path().join("previous")).unwrap();
        fs::write(&directory, b"not a directory").unwrap();

        let mut data = backend.data.lock().unwrap();
        let revision = data.revisions.settings;
        let mut config = data.state.config.clone();
        config.ram = 4096;
        let error = backend
            .save_config(&mut data, config, revision)
            .unwrap_err();
        assert_eq!(error.code, "IO_ERROR");
        assert_eq!(data.state.config.ram, LauncherConfig::default().ram);
        assert_eq!(data.revisions.settings, revision);
    }

    #[test]
    fn stale_revision_cannot_replace_saved_settings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(FILE_NAME);
        let backend = Backend::open(directory.path().to_path_buf(), || {
            Ok(directory.path().join("game"))
        })
        .unwrap();
        let saved = fs::read(&path).unwrap();
        let mut data = backend.data.lock().unwrap();
        let stale_revision = data.revisions.settings;
        data.touch(StateResource::Settings);
        let mut config = data.state.config.clone();
        config.data_source_mode = "custom".into();

        let error = backend
            .save_config(&mut data, config, stale_revision)
            .unwrap_err();
        assert_eq!(error.code, "CONFLICT");
        assert_eq!(data.state.config.data_source_mode, "default");
        assert_eq!(fs::read(&path).unwrap(), saved);
    }
}
