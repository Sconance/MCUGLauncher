//! 第三方前端看门狗：启动保护 + 聚焦心跳防卡死 + 重启自动回退官方前端包。
//!
//! - **启动保护**：加载第三方前端前写入 `frontend_boot.pending`；页面渲染完成且主线程
//!   正常跑过两帧 `requestAnimationFrame` 后调用 `confirm_frontend_boot` 清除该标记。
//! - **聚焦心跳保护**：第三方前端运行期间，宿主注入脚本定期发送内存心跳；后台监控线程
//!   仅在主窗口处于聚焦状态时检查心跳是否停滞（避免最小化后台节流或系统休眠误判）。
//!   若聚焦状态下连续 4 个周期（约 12 秒）无新心跳，写下 `frontend_unresponsive.pending`；
//!   一旦恢复心跳则自动清除。
//! - **重启回退**：下次启动检测到上述任一标记（或启动参数带 `--official-frontend` /
//!   `--safe-mode`），自动清空配置中的第三方前端并切回官方前端包，同时弹窗说明原因。

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    time::Duration,
};

use tauri::{AppHandle, Manager};

use crate::{frontend::Frontend, MAIN_LABEL};

const BOOT_PENDING_FILE: &str = "frontend_boot.pending";
const UNRESPONSIVE_FILE: &str = "frontend_unresponsive.pending";

/// 监控线程检查间隔（秒）。
const CHECK_INTERVAL_SECS: u64 = 3;

/// 主窗口聚焦状态下连续多少个周期无心跳即判定渲染进程卡死（4 × 3s ≈ 12s）。
const MAX_MISSED_FOCUSED_TICKS: u32 = 4;

/// 启动时触发自动回退官方前端包的原因。
#[derive(Debug, Clone)]
pub(crate) enum RecoveryReason {
    SafeModeArg,
    BootHang(String),
    Unresponsive(String),
}

impl RecoveryReason {
    pub(crate) fn user_message(&self) -> String {
        match self {
            RecoveryReason::SafeModeArg => {
                "检测到安全模式启动参数（--official-frontend），本次已改用官方前端包。".into()
            }
            RecoveryReason::BootHang(name) => format!(
                "检测到上次使用的第三方前端包（{name}）启动未完成或发生卡死，本次已自动切回官方前端包。\n\n\
                 可以在「设置 → 扩展」中重新选择或卸载该前端包。"
            ),
            RecoveryReason::Unresponsive(name) => format!(
                "检测到上次使用的第三方前端包（{name}）界面长时间无响应，本次已自动切回官方前端包。\n\n\
                 可以在「设置 → 扩展」中重新选择或卸载该前端包。"
            ),
        }
    }
}

/// 启动阶段消费并清理上一次留下的异常标记。
pub(crate) fn take_recovery_reason(config_dir: &Path) -> Option<RecoveryReason> {
    let safe_arg = std::env::args().any(|arg| arg == "--official-frontend" || arg == "--safe-mode");

    let boot_path = config_dir.join(BOOT_PENDING_FILE);
    let boot_label = read_and_remove_marker(&boot_path);

    let unresp_path = config_dir.join(UNRESPONSIVE_FILE);
    let unresp_label = read_and_remove_marker(&unresp_path);

    if safe_arg {
        return Some(RecoveryReason::SafeModeArg);
    }
    if let Some(name) = boot_label {
        return Some(RecoveryReason::BootHang(name));
    }
    if let Some(name) = unresp_label {
        return Some(RecoveryReason::Unresponsive(name));
    }
    None
}

fn read_and_remove_marker(path: &Path) -> Option<String> {
    if !path.exists() {
        return None;
    }
    let content = fs::read_to_string(path).unwrap_or_default();
    let _ = fs::remove_file(path);
    let trimmed = content.trim();
    Some(if trimmed.is_empty() {
        "第三方前端包".to_string()
    } else {
        trimmed.to_string()
    })
}

pub(crate) struct FrontendWatchdog {
    config_dir: PathBuf,
    monitoring_third_party: AtomicBool,
    boot_confirmed: AtomicBool,
    unresponsive_flagged: AtomicBool,
    heartbeat_seq: AtomicU64,
    current_label: Mutex<String>,
}

impl FrontendWatchdog {
    pub(crate) fn new(config_dir: PathBuf) -> Self {
        Self {
            config_dir,
            monitoring_third_party: AtomicBool::new(false),
            boot_confirmed: AtomicBool::new(false),
            unresponsive_flagged: AtomicBool::new(false),
            heartbeat_seq: AtomicU64::new(0),
            current_label: Mutex::new(String::new()),
        }
    }

    fn boot_marker_path(&self) -> PathBuf {
        self.config_dir.join(BOOT_PENDING_FILE)
    }

    fn unresponsive_marker_path(&self) -> PathBuf {
        self.config_dir.join(UNRESPONSIVE_FILE)
    }

    /// 每次启动或切换前端时调用：第三方前端写入启动标记，官方前端清理全部标记。
    pub(crate) fn begin_session(&self, frontend: Option<&Frontend>) {
        self.unresponsive_flagged.store(false, Ordering::SeqCst);
        let _ = fs::remove_file(self.unresponsive_marker_path());

        match frontend {
            Some(frontend) => {
                let label = format!("{} {}", frontend.manifest.name, frontend.manifest.version);
                if let Ok(mut guard) = self.current_label.lock() {
                    *guard = label.clone();
                }
                self.boot_confirmed.store(false, Ordering::SeqCst);
                self.heartbeat_seq.fetch_add(1, Ordering::SeqCst);
                self.monitoring_third_party.store(true, Ordering::SeqCst);
                if let Err(error) = fs::write(self.boot_marker_path(), &label) {
                    eprintln!("[mcugl] 写入前端启动保护标记失败：{error}");
                }
            }
            None => {
                self.monitoring_third_party.store(false, Ordering::SeqCst);
                self.boot_confirmed.store(true, Ordering::SeqCst);
                let _ = fs::remove_file(self.boot_marker_path());
                if let Ok(mut guard) = self.current_label.lock() {
                    guard.clear();
                }
            }
        }
    }

    /// 页面渲染完成且主线程通畅后由注入脚本调用，清除启动保护标记。
    pub(crate) fn confirm_boot(&self) {
        if !self.monitoring_third_party.load(Ordering::SeqCst) {
            return;
        }
        if !self.boot_confirmed.swap(true, Ordering::SeqCst) {
            let _ = fs::remove_file(self.boot_marker_path());
        }
        self.heartbeat();
    }

    /// 注入脚本定期上报的内存心跳（仅在恢复响应时才清理一次磁盘标记）。
    pub(crate) fn heartbeat(&self) {
        self.heartbeat_seq.fetch_add(1, Ordering::Relaxed);
        if self.unresponsive_flagged.swap(false, Ordering::SeqCst) {
            let _ = fs::remove_file(self.unresponsive_marker_path());
        }
    }

    fn mark_unresponsive(&self) {
        if self.unresponsive_flagged.swap(true, Ordering::SeqCst) {
            return;
        }
        let label = self
            .current_label
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|_| "第三方前端包".to_string());
        if let Err(error) = fs::write(self.unresponsive_marker_path(), &label) {
            eprintln!("[mcugl] 写入前端无响应标记失败：{error}");
        } else {
            eprintln!("[mcugl] 检测到第三方前端（{label}）聚焦状态下长时间无响应，已记录自动回退标记");
        }
    }
}

/// 启动后台心跳监控线程（仅监控第三方前端聚焦时的响应性）。
pub(crate) fn spawn_monitor(app: AppHandle) {
    let _ = std::thread::Builder::new()
        .name("mcugl-watchdog".into())
        .spawn(move || {
            let mut last_seq: u64 = 0;
            let mut missed_ticks: u32 = 0;
            loop {
                std::thread::sleep(Duration::from_secs(CHECK_INTERVAL_SECS));
                let Some(watchdog) = app.try_state::<FrontendWatchdog>() else {
                    continue;
                };
                if !watchdog.monitoring_third_party.load(Ordering::SeqCst)
                    || !watchdog.boot_confirmed.load(Ordering::SeqCst)
                {
                    missed_ticks = 0;
                    last_seq = watchdog.heartbeat_seq.load(Ordering::Relaxed);
                    continue;
                }

                // 仅当主窗口处于聚焦状态时检查心跳，避免最小化/后台节流或休眠误判。
                let main_focused = app
                    .webview_windows()
                    .iter()
                    .any(|(label, window)| {
                        label.starts_with(MAIN_LABEL) && window.is_focused().unwrap_or(false)
                    });
                if !main_focused {
                    missed_ticks = 0;
                    last_seq = watchdog.heartbeat_seq.load(Ordering::Relaxed);
                    continue;
                }

                let current_seq = watchdog.heartbeat_seq.load(Ordering::Relaxed);
                if current_seq != last_seq {
                    last_seq = current_seq;
                    missed_ticks = 0;
                } else {
                    missed_ticks += 1;
                    if missed_ticks >= MAX_MISSED_FOCUSED_TICKS {
                        watchdog.mark_unresponsive();
                    }
                }
            }
        });
}
