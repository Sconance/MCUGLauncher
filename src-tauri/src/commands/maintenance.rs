//! 文件操作在阻塞线程执行，排斥游戏启动和变更目录的命令。
use super::mod_download::error;
use crate::{model::ApiError, state::Backend};
use std::io;
use tauri::{AppHandle, Manager};

pub(super) fn failure(e: io::Error) -> ApiError {
    let code = match e.kind() {
        io::ErrorKind::NotFound => "NOT_FOUND",
        io::ErrorKind::AlreadyExists => "CONFLICT",
        io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => "VALIDATION_ERROR",
        _ => "IO_ERROR",
    };
    error(code, e)
}

pub(super) async fn run<T: Send + 'static>(
    app: AppHandle,
    job: impl FnOnce(&Backend) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tauri::async_runtime::spawn_blocking(move || {
        let backend = app.state::<Backend>();
        let _change = backend.begin_file_change()?;
        {
            let data = backend.data.lock().unwrap();
            if data
                .games
                .iter()
                .any(|g| !matches!(g.status.as_str(), "failed" | "exited"))
                || data
                    .tasks
                    .iter()
                    .any(|t| !matches!(t.status.as_str(), "failed" | "succeeded" | "cancelled"))
            {
                return Err(error(
                    "BUSY",
                    "请先退出游戏并等待任务结束，再操作本地文件。",
                ));
            }
        }
        job(&backend)
    })
    .await
    .map_err(|e| error("IO_ERROR", e))?
}
