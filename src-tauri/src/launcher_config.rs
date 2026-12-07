use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::model::{DataSourceSet, InstanceCatalogInfo};

pub(crate) const FILE_NAME: &str = "mcuglauncher.conf.json";

pub(crate) const DEFAULT_ESCAPE_SHORTCUT: &str = "Ctrl+Alt+C";

fn default_escape_shortcut() -> String {
    DEFAULT_ESCAPE_SHORTCUT.into()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OfflineAccountConfig {
    pub id: String,
    pub player: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LauncherConfig {
    #[serde(default, rename = "root", skip_serializing)]
    legacy_root: Option<String>,
    #[serde(default)]
    pub game_roots: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_instance_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_account_id: Option<String>,
    pub java: String,
    pub width: i32,
    pub height: i32,
    pub ram: i32,
    pub auto_memory: bool,
    pub auto_chinese: bool,
    pub anonymous: bool,
    pub custom_data_sources: DataSourceSet,
    pub data_source_mode: String,
    /// 选中的第三方前端 identifier；`None` 表示使用官方前端。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontend: Option<String>,
    /// 是否启用窗口级「强制切回官方前端包」快捷键（默认关闭）。
    #[serde(default)]
    pub escape_shortcut_enabled: bool,
    /// 窗口级「强制切回官方前端包」快捷键（默认 `Ctrl+Alt+C`）。
    #[serde(default = "default_escape_shortcut")]
    pub escape_shortcut: String,
    /// 社区身份密钥。不参与鉴权，只用于在社区内容里署名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community_key: Option<String>,
    /// 本机管理员密钥。首次校验成功即写入，之后必须完全一致。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin_key: Option<String>,
    /// 离线账号使用的本地皮肤 PNG 绝对路径。`None` 表示用默认皮肤。
    ///
    /// 只影响离线账号：正版与 MUA 的皮肤来自认证站，不能在这里覆盖。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_skin: Option<String>,
    /// 用户是否主动删除了内置离线账号；在「添加账号 → 离线模式」重新启用时清零。
    #[serde(default)]
    pub offline_account_hidden: bool,
    /// 用户通过「添加账号 → 离线模式」手动创建的离线账号列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offline_accounts: Vec<OfflineAccountConfig>,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            legacy_root: None,
            game_roots: Vec::new(),
            selected_instance_id: None,
            active_account_id: None,
            java: String::new(),
            width: 1280,
            height: 720,
            ram: 8192,
            auto_memory: true,
            auto_chinese: true,
            anonymous: false,
            custom_data_sources: DataSourceSet::default(),
            data_source_mode: "default".into(),
            frontend: None,
            escape_shortcut_enabled: false,
            escape_shortcut: default_escape_shortcut(),
            community_key: None,
            admin_key: None,
            offline_skin: None,
            offline_account_hidden: false,
            offline_accounts: Vec::new(),
        }
    }
}

impl LauncherConfig {
    pub(crate) fn retain_instance_selection(&mut self, catalog: &InstanceCatalogInfo) {
        if self
            .selected_instance_id
            .as_ref()
            .is_some_and(|id| !catalog.items.iter().any(|instance| &instance.id == id))
        {
            self.selected_instance_id = None;
        }
    }

    pub(crate) fn root(&self) -> &str {
        self.game_roots.first().map_or("", String::as_str)
    }

    pub(crate) fn select_root(&mut self, root: String) {
        self.game_roots
            .retain(|entry| Path::new(entry) != Path::new(&root));
        self.game_roots.insert(0, root);
    }

    pub(crate) fn remove_root(&mut self, root: &str) {
        self.game_roots.retain(|entry| entry != root);
    }

    pub(crate) fn load_or_create(
        directory: &Path,
        default_game_root: impl FnOnce() -> io::Result<PathBuf>,
    ) -> io::Result<Self> {
        let path = directory.join(FILE_NAME);
        match Self::read(&path) {
            Ok(mut config) => {
                if let Some(root) = config.legacy_root.take() {
                    if !root.is_empty() {
                        config.select_root(root);
                    }
                    config.save(directory)?;
                }
                return Ok(config);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }

        let root = default_game_root()?.to_string_lossy().into_owned();
        let mut config = Self::default();
        config.select_root(root);
        fs::create_dir_all(directory)?;
        match config.stage(directory)?.persist_noclobber(&path) {
            Ok(_) => Ok(config),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Self::read(&path),
            Err(error) => Err(error.error),
        }
    }

    pub(crate) fn save(&self, directory: &Path) -> io::Result<()> {
        self.stage(directory)?
            .persist(directory.join(FILE_NAME))
            .map_err(|error| error.error)?;
        Ok(())
    }

    fn read(path: &Path) -> io::Result<Self> {
        let contents = fs::read(path)?;
        serde_json::from_slice(&contents).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {error}", path.display()),
            )
        })
    }

    fn stage(&self, directory: &Path) -> io::Result<NamedTempFile> {
        let mut file = NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(file.as_file_mut(), self)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        Ok(file)
    }
}
