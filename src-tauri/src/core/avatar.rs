//! 账号头像解析与离线皮肤本地缓存。
//!
//! 真实皮肤文件读写与 base64 编码独立于 `demo.rs` 和全局状态锁：
//! - `AvatarCache` 只在极短的临界区内比对 `(path, len, modified)` 缓存键，
//!   磁盘读取、PNG 校验和 base64 编码均在无锁状态下完成；
//! - 文件内容变更（体积或修改时间变化）时自动刷新缓存；
//! - 读取失败时退回内置占位图并标记 `fallback = true`。

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};

use base64::Engine;

use crate::model::AvatarInfo;

/// 缺少真实头像或读取失败时的内置占位图路径。
pub const FALLBACK_AVATAR: &str = "/MCUGLogo.svg";

/// 离线皮肤文件体积上限（2 MB）。
const MAX_SKIN_BYTES: usize = 2 * 1024 * 1024;

/// 临时文件递增序号，避免同进程并发保存离线皮肤时复用同一个 `.tmp` 路径。
static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 写入离线皮肤时可能出现的错误。
#[derive(Debug)]
pub enum SkinSaveError {
    /// 源文件不存在或不是合规皮肤 PNG。
    Validation { message: String, detail: String },
    /// 读写文件系统失败。
    Io { message: String, retryable: bool },
}

/// 已成功落盘并完成编码的离线皮肤。
#[derive(Debug, Clone)]
pub struct SavedOfflineSkin {
    pub destination: PathBuf,
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub data_url: String,
}

#[derive(Debug, Clone)]
struct CachedSkin {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    data_url: String,
}

/// 离线皮肤的进程内 data URL 缓存，独立于 `Backend::data` 锁。
#[derive(Debug, Default)]
pub struct AvatarCache {
    skin: Mutex<Option<CachedSkin>>,
}

impl AvatarCache {
    /// 解析当前账号头像。
    ///
    /// 仅在 `account_kind == "offline"` 且配置了非空 `offline_skin` 时读取本地皮肤；
    /// 正版与 MUA 账号走默认占位头像。所有磁盘 IO 与编码都不持有任何锁。
    pub fn resolve(
        &self,
        player: &str,
        account_kind: &str,
        offline_skin: Option<&str>,
    ) -> AvatarInfo {
        if account_kind != "offline" {
            return fallback_avatar(player, account_kind);
        }
        let Some(raw_path) = offline_skin.filter(|path| !path.is_empty()) else {
            return fallback_avatar(player, account_kind);
        };
        let path = Path::new(raw_path);
        let label = skin_label(path);
        match self.load_skin_data_url(path) {
            Some(data_url) => AvatarInfo {
                image: data_url,
                label,
                fallback: false,
                account: account_kind.into(),
                player: player.into(),
            },
            None => AvatarInfo {
                image: FALLBACK_AVATAR.into(),
                label,
                fallback: true,
                account: account_kind.into(),
                player: player.into(),
            },
        }
    }

    /// 用刚落盘的皮肤结果直接更新缓存，避免重复读盘和二次编码。
    pub fn store_saved(&self, saved: &SavedOfflineSkin) {
        let mut guard = self.skin.lock().unwrap();
        *guard = Some(CachedSkin {
            path: saved.destination.clone(),
            len: saved.len,
            modified: saved.modified,
            data_url: saved.data_url.clone(),
        });
    }

    /// 清除已缓存的皮肤。
    pub fn clear(&self) {
        *self.skin.lock().unwrap() = None;
    }

    fn load_skin_data_url(&self, path: &Path) -> Option<String> {
        let metadata = match fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => metadata,
            _ => {
                self.invalidate_if_matches(path);
                return None;
            }
        };
        let len = metadata.len();
        if len > MAX_SKIN_BYTES as u64 {
            self.invalidate_if_matches(path);
            return None;
        }
        let modified = metadata.modified().ok();

        if let Some(hit) = self.cached_hit(path, len, modified) {
            return Some(hit);
        }

        // 无锁状态下执行磁盘读取与 base64 编码。
        let bytes = match fs::read(path) {
            Ok(bytes) if bytes.len() <= MAX_SKIN_BYTES => bytes,
            _ => {
                self.invalidate_if_matches(path);
                return None;
            }
        };
        let data_url = encode_png_data_url(&bytes);

        // 读取完成后以最新元数据回填缓存（若期间文件被改写，下次 stat 会自然失效）。
        let mut guard = self.skin.lock().unwrap();
        *guard = Some(CachedSkin {
            path: path.to_path_buf(),
            len,
            modified,
            data_url: data_url.clone(),
        });
        Some(data_url)
    }

    fn cached_hit(&self, path: &Path, len: u64, modified: Option<SystemTime>) -> Option<String> {
        let guard = self.skin.lock().unwrap();
        guard
            .as_ref()
            .filter(|entry| entry.path == path && entry.len == len && entry.modified == modified)
            .map(|entry| entry.data_url.clone())
    }

    fn invalidate_if_matches(&self, path: &Path) {
        let mut guard = self.skin.lock().unwrap();
        if guard.as_ref().is_some_and(|entry| entry.path == path) {
            *guard = None;
        }
    }
}

/// 构造账号类型的内置占位头像（无磁盘 IO）。
pub fn fallback_avatar(player: &str, account_kind: &str) -> AvatarInfo {
    let label = match account_kind {
        "microsoft" => "正版账号 · 在线验证",
        "mua" => "MUA 账号 · 外置登录",
        _ => "离线账号 · 本地启动",
    };
    AvatarInfo {
        image: FALLBACK_AVATAR.into(),
        label: label.into(),
        fallback: true,
        account: account_kind.into(),
        player: player.into(),
    }
}

/// 校验并原子复制离线皮肤 PNG 到数据目录，同时返回可直接缓存的 data URL。
pub fn save_offline_skin(
    data_dir: &Path,
    source: &Path,
) -> Result<SavedOfflineSkin, SkinSaveError> {
    if !source.is_file() {
        return Err(SkinSaveError::Validation {
            message: format!("找不到皮肤文件：{}", source.display()),
            detail: "请选择存在的 PNG 文件。".into(),
        });
    }
    let bytes = fs::read(source).map_err(|error| SkinSaveError::Io {
        message: format!("无法读取皮肤文件：{error}"),
        retryable: false,
    })?;
    validate_skin_png(&bytes).map_err(|message| SkinSaveError::Validation {
        message,
        detail: "皮肤必须是合法的 PNG 文件。".into(),
    })?;

    // 复制到数据目录：用户移动或删除原文件后皮肤仍然有效。
    let directory = data_dir.join("skins");
    fs::create_dir_all(&directory).map_err(|error| io_save_error("无法创建皮肤目录", error))?;
    let destination = directory.join("offline-skin.png");

    // 先落盘到临时文件再原子 rename 覆盖，避免中途失败损坏已有皮肤。
    let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
    let staging = directory.join(format!("offline-skin-{}-{seq}.png.tmp", std::process::id()));
    fs::write(&staging, &bytes).map_err(|error| io_save_error("无法保存皮肤", error))?;
    if let Err(error) = fs::rename(&staging, &destination) {
        let _ = fs::remove_file(&staging);
        return Err(io_save_error("无法保存皮肤", error));
    }

    let metadata = fs::metadata(&destination).ok();
    let len = metadata
        .as_ref()
        .map(fs::Metadata::len)
        .unwrap_or(bytes.len() as u64);
    let modified = metadata.and_then(|meta| meta.modified().ok());
    let data_url = encode_png_data_url(&bytes);

    Ok(SavedOfflineSkin {
        destination,
        len,
        modified,
        data_url,
    })
}

/// 校验皮肤 PNG：签名、IHDR 尺寸与体积上限。
///
/// 尺寸规则与 `PngSkinReader` 一致：边长是 64 的整数倍（最大 1024），
/// 且高等于边长或边长的一半（64×64 / 64×32 两种经典布局）。
pub fn validate_skin_png(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 33 {
        return Err("文件太小，不是完整的 PNG。".into());
    }
    if bytes.len() > MAX_SKIN_BYTES {
        return Err("皮肤文件不能超过 2 MB。".into());
    }
    if bytes[..8] != [137, 80, 78, 71, 13, 10, 26, 10] {
        return Err("文件头不是 PNG 签名。".into());
    }
    if &bytes[12..16] != b"IHDR" {
        return Err("PNG 缺少 IHDR 块。".into());
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if !(64..=1024).contains(&width) || !width.is_multiple_of(64) {
        return Err("皮肤宽度必须是 64 的整数倍（最大 1024）。".into());
    }
    // `height` 来自外部文件头，用 checked_mul 避免 debug 下 u32 溢出 panic。
    if height != width && height.checked_mul(2) != Some(width) {
        return Err("皮肤高度必须是宽度本身或宽度的一半。".into());
    }
    Ok(())
}

/// 把 PNG 字节编码为前端 `<img>` 可直接使用的 data URL。
pub fn encode_png_data_url(bytes: &[u8]) -> String {
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn skin_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "本地皮肤".into())
}

fn io_save_error(prefix: &str, error: io::Error) -> SkinSaveError {
    SkinSaveError::Io {
        message: format!("{prefix}：{error}"),
        retryable: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_skin_png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(40);
        bytes.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        bytes
    }

    #[test]
    fn validates_skin_png_dimensions_and_signature() {
        assert!(validate_skin_png(&fake_skin_png(64, 64)).is_ok());
        assert!(validate_skin_png(&fake_skin_png(64, 32)).is_ok());
        assert!(validate_skin_png(&fake_skin_png(128, 64)).is_ok());
        assert!(validate_skin_png(&fake_skin_png(1024, 1024)).is_ok());

        assert!(validate_skin_png(b"too short").is_err());
        assert!(validate_skin_png(&fake_skin_png(32, 32)).is_err());
        assert!(validate_skin_png(&fake_skin_png(100, 100)).is_err());
        assert!(validate_skin_png(&fake_skin_png(64, 48)).is_err());
        assert!(validate_skin_png(&fake_skin_png(64, u32::MAX)).is_err());
    }

    #[test]
    fn non_offline_accounts_ignore_local_skin_file() {
        let temp = tempfile::tempdir().unwrap();
        let skin = temp.path().join("steve.png");
        fs::write(&skin, fake_skin_png(64, 64)).unwrap();

        let cache = AvatarCache::default();
        let avatar = cache.resolve("XiaoMu", "microsoft", skin.to_str());
        assert!(avatar.fallback);
        assert_eq!(avatar.image, FALLBACK_AVATAR);
        assert_eq!(avatar.account, "microsoft");
    }

    #[test]
    fn caches_offline_skin_and_refreshes_when_file_changes() {
        let temp = tempfile::tempdir().unwrap();
        let skin = temp.path().join("steve.png");
        let first_bytes = fake_skin_png(64, 64);
        fs::write(&skin, &first_bytes).unwrap();

        let cache = AvatarCache::default();
        let first = cache.resolve("LocalPlayer", "offline", skin.to_str());
        assert!(!first.fallback);
        assert_eq!(first.image, encode_png_data_url(&first_bytes));
        assert_eq!(first.label, "steve.png");

        // 命中缓存：再次读取返回完全一致的结果。
        let cached = cache.resolve("LocalPlayer", "offline", skin.to_str());
        assert_eq!(cached.image, first.image);

        // 文件体积变化时自动失效并重新编码。
        let mut updated_bytes = fake_skin_png(128, 64);
        updated_bytes.extend_from_slice(b"extra-payload");
        fs::write(&skin, &updated_bytes).unwrap();
        let refreshed = cache.resolve("LocalPlayer", "offline", skin.to_str());
        assert!(!refreshed.fallback);
        assert_eq!(refreshed.image, encode_png_data_url(&updated_bytes));
        assert_ne!(refreshed.image, first.image);

        // 文件被删除时退回占位图并清空缓存。
        fs::remove_file(&skin).unwrap();
        let missing = cache.resolve("LocalPlayer", "offline", skin.to_str());
        assert!(missing.fallback);
        assert_eq!(missing.image, FALLBACK_AVATAR);

        // 超过体积上限的本地文件直接退回占位图，不读入内存编码。
        let oversized = temp.path().join("oversized.png");
        fs::write(&oversized, vec![0u8; MAX_SKIN_BYTES + 1]).unwrap();
        let rejected = cache.resolve("LocalPlayer", "offline", oversized.to_str());
        assert!(rejected.fallback);
        assert_eq!(rejected.image, FALLBACK_AVATAR);
    }

    #[test]
    fn save_offline_skin_copies_file_and_populates_cache() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("input.png");
        let data_dir = temp.path().join("data");
        let png = fake_skin_png(64, 32);
        fs::write(&source, &png).unwrap();

        let saved = save_offline_skin(&data_dir, &source).unwrap();
        assert_eq!(
            saved.destination,
            data_dir.join("skins").join("offline-skin.png")
        );
        assert!(saved.destination.is_file());
        assert_eq!(saved.data_url, encode_png_data_url(&png));

        let cache = AvatarCache::default();
        cache.store_saved(&saved);
        let avatar = cache.resolve("LocalPlayer", "offline", saved.destination.to_str());
        assert!(!avatar.fallback);
        assert_eq!(avatar.image, saved.data_url);
    }
}
