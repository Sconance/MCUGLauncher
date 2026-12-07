//! 账号头像解析与离线皮肤本地缓存。
//!
//! 真实皮肤文件读写与 base64 编码独立于 `demo.rs` 和全局状态锁：
//! - `AvatarCache` 只在极短的临界区内比对 `(path, len, modified)` 缓存键，
//!   磁盘读取、PNG 校验和 base64 编码均在无锁状态下完成；
//! - 文件内容变更（体积或修改时间变化）时自动刷新缓存；
//! - 读取失败时退回内置占位图并标记 `fallback = true`。

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use base64::Engine;
use reqwest::Url;
use serde::Deserialize;

use crate::model::AvatarInfo;

/// 缺少真实头像或读取失败时的内置占位图路径。
pub const FALLBACK_AVATAR: &str = "/MCUGLogo.svg";

/// 离线皮肤文件体积上限（2 MB）。
const MAX_SKIN_BYTES: usize = 2 * 1024 * 1024;

/// 微软正版皮肤缓存有效期（6 小时内复用本地缓存，避免重复请求 Mojang）。
const MICROSOFT_SKIN_TTL: Duration = Duration::from_secs(6 * 60 * 60);

/// 拉取失败后的短暂冷却时间（2 分钟），避免断网时每次切页反复卡超时。
const MICROSOFT_RETRY_COOLDOWN: Duration = Duration::from_secs(120);

/// Mojang Session Server 档案查询基址（公开接口，按 UUID 获取当前皮肤纹理地址）。
const MOJANG_SESSION_PROFILE_BASE: &str =
    "https://sessionserver.mojang.com/session/minecraft/profile";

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

#[derive(Debug, Clone)]
struct CachedMicrosoftSkin {
    fetched_at: Instant,
    data_url: Option<String>,
    cape_data_url: Option<String>,
}

/// 离线与微软正版皮肤的进程内 data URL 缓存，独立于 `Backend::data` 锁。
#[derive(Debug, Default)]
pub struct AvatarCache {
    skin: Mutex<Option<CachedSkin>>,
    microsoft: Mutex<HashMap<String, CachedMicrosoftSkin>>,
}

impl AvatarCache {
    /// 解析当前账号头像。
    ///
    /// - 离线账号：配置了非空 `offline_skin` 时读取本地皮肤 PNG；
    /// - 微软正版账号：按 UUID 从 Mojang Session Server 拉取并缓存到本地 `skins/microsoft-<uuid>.png`；
    /// - 其他或拉取失败时退回内置占位图并标记 `fallback = true`。
    ///
    /// 所有磁盘 IO、网络请求与 base64 编码均在无全局锁状态下完成。
    pub fn resolve(
        &self,
        player: &str,
        account_kind: &str,
        offline_skin: Option<&str>,
    ) -> AvatarInfo {
        self.resolve_with_account(player, account_kind, None, offline_skin, None, false)
    }

    pub fn resolve_with_account(
        &self,
        player: &str,
        account_kind: &str,
        account_id: Option<&str>,
        offline_skin: Option<&str>,
        data_dir: Option<&Path>,
        force_refresh: bool,
    ) -> AvatarInfo {
        if account_kind == "microsoft" {
            if let Some(uuid) = account_id.and_then(extract_microsoft_uuid) {
                return self.resolve_microsoft(player, uuid, data_dir, force_refresh);
            }
            return fallback_avatar(player, account_kind);
        }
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

    fn resolve_microsoft(
        &self,
        player: &str,
        uuid: &str,
        data_dir: Option<&Path>,
        force_refresh: bool,
    ) -> AvatarInfo {
        // 1. 进程内缓存命中（成功项在 TTL 内直接返回；失败项在冷却期内避免反复卡网络）
        if !force_refresh && let Some(cached) = self.microsoft.lock().unwrap().get(uuid).cloned() {
            let ttl = if cached.data_url.is_some() {
                MICROSOFT_SKIN_TTL
            } else {
                MICROSOFT_RETRY_COOLDOWN
            };
            if cached.fetched_at.elapsed() < ttl {
                return match cached.data_url {
                    Some(data_url) => AvatarInfo {
                        image: data_url,
                        label: "正版账号 · 微软皮肤".into(),
                        fallback: false,
                        account: "microsoft".into(),
                        player: player.into(),
                    },
                    None => fallback_avatar(player, "microsoft"),
                };
            }
        }

        // 2. 本地磁盘缓存若仍在 TTL 内，直接加载，无需联网
        let disk_path = data_dir.map(|dir| microsoft_skin_path(dir, uuid));
        let cape_disk_path = data_dir.map(|dir| microsoft_cape_path(dir, uuid));
        if !force_refresh
            && let Some(path) = disk_path.as_deref()
            && is_fresh_disk_skin(path, MICROSOFT_SKIN_TTL)
            && let Some(data_url) = read_validated_skin_data_url(path)
        {
            let cape_data_url = cape_disk_path
                .as_deref()
                .and_then(read_validated_png_data_url);
            self.store_microsoft(uuid, Some(data_url.clone()), cape_data_url);
            return AvatarInfo {
                image: data_url,
                label: "正版账号 · 微软皮肤".into(),
                fallback: false,
                account: "microsoft".into(),
                player: player.into(),
            };
        }

        // 3. 向 Mojang Session Server 拉取最新皮肤与披风并落盘缓存；断网时兜底使用本地旧缓存
        match fetch_microsoft_textures(uuid) {
            Ok(FetchedMicrosoftTextures {
                skin: skin_bytes,
                cape: cape_bytes,
            }) => {
                let cape_data_url = match cape_bytes {
                    Some(bytes) => {
                        if let Some(path) = cape_disk_path.as_deref() {
                            let _ = write_skin_atomically(path, &bytes);
                        }
                        Some(encode_png_data_url(&bytes))
                    }
                    None => {
                        if let Some(path) = cape_disk_path.as_deref() {
                            let _ = fs::remove_file(path);
                        }
                        None
                    }
                };
                match skin_bytes {
                    Some(bytes) => {
                        if let Some(path) = disk_path.as_deref() {
                            let _ = write_skin_atomically(path, &bytes);
                        }
                        let data_url = encode_png_data_url(&bytes);
                        self.store_microsoft(uuid, Some(data_url.clone()), cape_data_url);
                        AvatarInfo {
                            image: data_url,
                            label: "正版账号 · 微软皮肤".into(),
                            fallback: false,
                            account: "microsoft".into(),
                            player: player.into(),
                        }
                    }
                    None => {
                        self.store_microsoft(uuid, None, cape_data_url);
                        fallback_avatar(player, "microsoft")
                    }
                }
            }
            Err(_) => {
                let cape_data_url = cape_disk_path
                    .as_deref()
                    .and_then(read_validated_png_data_url);
                if let Some(path) = disk_path.as_deref()
                    && let Some(data_url) = read_validated_skin_data_url(path)
                {
                    self.store_microsoft(uuid, Some(data_url.clone()), cape_data_url);
                    return AvatarInfo {
                        image: data_url,
                        label: "正版账号 · 微软皮肤（缓存）".into(),
                        fallback: false,
                        account: "microsoft".into(),
                        player: player.into(),
                    };
                }
                self.store_microsoft(uuid, None, cape_data_url);
                fallback_avatar(player, "microsoft")
            }
        }
    }

    /// 读取微软正版账号的披风 data URL；无披风或非微软账号时返回 `None`。
    pub fn resolve_cape(
        &self,
        account_kind: &str,
        account_id: Option<&str>,
        data_dir: Option<&Path>,
        force_refresh: bool,
    ) -> Option<String> {
        if account_kind != "microsoft" {
            return None;
        }
        let uuid = account_id.and_then(extract_microsoft_uuid)?;
        if !force_refresh
            && let Some(cached) = self.microsoft.lock().unwrap().get(uuid).cloned()
            && cached.fetched_at.elapsed() < MICROSOFT_SKIN_TTL
        {
            return cached.cape_data_url;
        }
        // 复用 resolve_microsoft 完成缓存读取或远程拉取，避免重复请求 Mojang。
        let _ = self.resolve_microsoft("", uuid, data_dir, force_refresh);
        self.microsoft
            .lock()
            .unwrap()
            .get(uuid)
            .and_then(|cached| cached.cape_data_url.clone())
    }

    fn store_microsoft(&self, uuid: &str, data_url: Option<String>, cape_data_url: Option<String>) {
        self.microsoft.lock().unwrap().insert(
            uuid.to_owned(),
            CachedMicrosoftSkin {
                fetched_at: Instant::now(),
                data_url,
                cape_data_url,
            },
        );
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

/// 从 `microsoft:<uuid>` 提取合法的 32 位十六进制 UUID。
fn extract_microsoft_uuid(account_id: &str) -> Option<&str> {
    let uuid = account_id.strip_prefix("microsoft:")?;
    (uuid.len() == 32 && uuid.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(uuid)
}

fn microsoft_skin_path(data_dir: &Path, uuid: &str) -> PathBuf {
    data_dir
        .join("skins")
        .join(format!("microsoft-{}.png", uuid.to_ascii_lowercase()))
}

fn microsoft_cape_path(data_dir: &Path, uuid: &str) -> PathBuf {
    data_dir
        .join("skins")
        .join(format!("microsoft-{}-cape.png", uuid.to_ascii_lowercase()))
}

fn is_valid_png_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 33
        && bytes.len() <= MAX_SKIN_BYTES
        && bytes[..8] == [137, 80, 78, 71, 13, 10, 26, 10]
        && &bytes[12..16] == b"IHDR"
}

fn read_validated_png_data_url(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_SKIN_BYTES as u64 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if !is_valid_png_bytes(&bytes) {
        return None;
    }
    Some(encode_png_data_url(&bytes))
}

/// 将前端传入的 PNG data URL 解码校验后写入用户选择的本地路径。
pub fn export_skin_data_url(destination: &Path, data_url: &str) -> Result<(), SkinSaveError> {
    let encoded = data_url
        .trim()
        .strip_prefix("data:image/png;base64,")
        .ok_or_else(|| SkinSaveError::Validation {
            message: "皮肤数据不是有效的 PNG 编码。".into(),
            detail: "仅支持导出 PNG 格式的皮肤图像。".into(),
        })?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| SkinSaveError::Validation {
            message: "皮肤数据解码失败。".into(),
            detail: "Base64 内容无效。".into(),
        })?;
    if !is_valid_png_bytes(&bytes) {
        return Err(SkinSaveError::Validation {
            message: "皮肤数据不是合法的 PNG 文件。".into(),
            detail: "文件头校验未通过或超过 2 MB。".into(),
        });
    }
    write_skin_atomically(destination, &bytes)
        .map_err(|error| io_save_error("无法保存皮肤到本地", error))
}

fn is_fresh_disk_skin(path: &Path, ttl: Duration) -> bool {
    fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age < ttl)
}

fn read_validated_skin_data_url(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_SKIN_BYTES as u64 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    validate_skin_png(&bytes).ok()?;
    Some(encode_png_data_url(&bytes))
}

fn write_skin_atomically(destination: &Path, bytes: &[u8]) -> io::Result<()> {
    let directory = destination
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "皮肤目标目录无效"))?;
    fs::create_dir_all(directory)?;
    let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
    let staging = directory.join(format!("skin-{}-{seq}.png.tmp", std::process::id()));
    fs::write(&staging, bytes)?;
    if let Err(error) = fs::rename(&staging, destination) {
        let _ = fs::remove_file(&staging);
        return Err(error);
    }
    Ok(())
}

#[derive(Deserialize)]
struct SessionProfile {
    #[serde(default)]
    properties: Vec<ProfileProperty>,
}

#[derive(Deserialize)]
struct ProfileProperty {
    name: String,
    value: String,
}

#[derive(Deserialize)]
struct TexturesPayload {
    #[serde(default)]
    textures: TexturesMap,
}

#[derive(Default, Deserialize)]
struct TexturesMap {
    #[serde(rename = "SKIN")]
    skin: Option<SkinTexture>,
    #[serde(rename = "CAPE")]
    cape: Option<SkinTexture>,
}

#[derive(Deserialize)]
struct SkinTexture {
    url: String,
}

/// 从 Mojang Session Server 响应中解析并校验官方皮肤与披风 URL（升级为 HTTPS 且限制域名）。
fn extract_mojang_texture_urls(profile_json: &[u8]) -> (Option<String>, Option<String>) {
    let Ok(profile) = serde_json::from_slice::<SessionProfile>(profile_json) else {
        return (None, None);
    };
    let Some(prop) = profile
        .properties
        .into_iter()
        .find(|item| item.name == "textures")
    else {
        return (None, None);
    };
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(prop.value.trim()) else {
        return (None, None);
    };
    let Ok(payload) = serde_json::from_slice::<TexturesPayload>(&decoded) else {
        return (None, None);
    };
    let skin_url = payload
        .textures
        .skin
        .and_then(|item| normalize_mojang_texture_url(&item.url));
    let cape_url = payload
        .textures
        .cape
        .and_then(|item| normalize_mojang_texture_url(&item.url));
    (skin_url, cape_url)
}

#[cfg(test)]
fn extract_mojang_skin_url(profile_json: &[u8]) -> Option<String> {
    extract_mojang_texture_urls(profile_json).0
}

fn normalize_mojang_texture_url(raw: &str) -> Option<String> {
    let mut url = Url::parse(raw.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    if host != "textures.minecraft.net" {
        return None;
    }
    if url.scheme() == "http" {
        let _ = url.set_scheme("https");
    }
    Some(url.into())
}

#[derive(Default)]
struct FetchedMicrosoftTextures {
    skin: Option<Vec<u8>>,
    cape: Option<Vec<u8>>,
}

fn fetch_microsoft_textures(uuid: &str) -> Result<FetchedMicrosoftTextures, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;

    let profile_url = format!("{MOJANG_SESSION_PROFILE_BASE}/{uuid}");
    let response = client
        .get(&profile_url)
        .send()
        .map_err(|error| error.to_string())?;
    if response.status() == reqwest::StatusCode::NO_CONTENT
        || response.status() == reqwest::StatusCode::NOT_FOUND
    {
        return Ok(FetchedMicrosoftTextures::default());
    }
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    let profile_bytes = response.bytes().map_err(|error| error.to_string())?;
    let (skin_url, cape_url) = extract_mojang_texture_urls(&profile_bytes);

    let skin_bytes = if let Some(url) = skin_url {
        let skin_response = client.get(&url).send().map_err(|error| error.to_string())?;
        if !skin_response.status().is_success() {
            return Err(format!("HTTP {}", skin_response.status().as_u16()));
        }
        if skin_response
            .content_length()
            .is_some_and(|len| len > MAX_SKIN_BYTES as u64)
        {
            None
        } else {
            let bytes = skin_response.bytes().map_err(|error| error.to_string())?;
            if bytes.len() <= MAX_SKIN_BYTES && validate_skin_png(&bytes).is_ok() {
                Some(bytes.to_vec())
            } else {
                None
            }
        }
    } else {
        None
    };

    // 披风拉取失败不影响主皮肤展示，尽量获取并校验 PNG。
    let cape_bytes = cape_url.and_then(|url| {
        let resp = client.get(&url).send().ok()?;
        if !resp.status().is_success() {
            return None;
        }
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_SKIN_BYTES as u64)
        {
            return None;
        }
        let bytes = resp.bytes().ok()?;
        is_valid_png_bytes(&bytes).then(|| bytes.to_vec())
    });

    Ok(FetchedMicrosoftTextures {
        skin: skin_bytes,
        cape: cape_bytes,
    })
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

    #[test]
    fn extracts_and_validates_mojang_skin_url_from_profile() {
        let textures = serde_json::json!({
            "textures": {
                "SKIN": {
                    "url": "http://textures.minecraft.net/texture/abcdef123456"
                }
            }
        });
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(textures.to_string().as_bytes());
        let profile = serde_json::json!({
            "id": "0123456789abcdef0123456789abcdef",
            "name": "Player",
            "properties": [{ "name": "textures", "value": encoded }]
        });
        assert_eq!(
            extract_mojang_skin_url(profile.to_string().as_bytes()).as_deref(),
            Some("https://textures.minecraft.net/texture/abcdef123456")
        );
        // 拒绝非官方纹理域名，防止 SSRF。
        assert_eq!(
            normalize_mojang_texture_url("https://evil.example.com/skin.png"),
            None
        );
    }
}
