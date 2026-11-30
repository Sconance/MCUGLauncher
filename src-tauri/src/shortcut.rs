//! 窗口级强制切回官方前端包动作（由开发者选项控制开关与键位，默认关闭）。
//!
//! 触发后：清掉进程内的 `MCUGL_FRONTEND` 覆盖，清掉配置里选中的前端，然后原地
//! 重建主窗口（`switch_frontend`）。进程不退出，启动器和已加载的数据都还在。

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager};

use crate::{
    frontend::{self, FrontendState},
    report_warning,
    state::Backend,
};

/// 防止长按连发或并发重复触发窗口重建。
static SWITCHING: AtomicBool = AtomicBool::new(false);

/// 切回官方前端。必须在**非事件循环线程**上调用（建窗会阻塞等待事件循环处理）。
fn force_official(app: &AppHandle) {
    let Some(state) = app.try_state::<FrontendState>() else {
        return;
    };
    // 已经在官方前端时不做任何事，避免误触后无谓重建窗口。
    if state.current().is_none() {
        return;
    }

    eprintln!("[mcugl] 收到窗口级切回快捷键：强制切回官方前端");

    // SAFETY: 修改进程环境变量。这次写入只影响本进程内后续的解析；即使与其它
    // 读取并发，也不会造成内存不安全。
    unsafe {
        std::env::remove_var(frontend::FRONTEND_ENV);
    }

    if let Some(backend) = app.try_state::<Backend>() {
        if let Ok(mut data) = backend.data.lock() {
            if data.state.config.frontend.is_some() {
                data.state.config.frontend = None;
                if let Err(error) = data.state.config.save(backend.config_dir()) {
                    eprintln!("[mcugl] 清除前端选择失败：{error}");
                }
            }
        }
    }

    if let Err(error) = crate::switch_frontend(app, None) {
        report_warning(
            app,
            "无法切回官方前端",
            &format!("{error}\n\n可以关闭启动器后重新打开。"),
        );
    }
}

/// 在独立线程触发切回官方前端包（避免阻塞事件循环线程）。
pub(crate) fn trigger_force_official(app: AppHandle) {
    if SWITCHING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("mcugl-escape-shortcut".into())
        .spawn(move || {
            force_official(&app);
            SWITCHING.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        SWITCHING.store(false, Ordering::SeqCst);
    }
}
