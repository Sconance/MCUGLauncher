//! 实例维护和启动设置命令。
//!
//! 所有已安装实例操作使用稳定 `instanceId`；危险操作先生成绑定修订号的计划，
//! 执行阶段必须再次校验计划有效期和目标修订号。

use super::{
    instance_mods::registered_instance_path,
    maintenance::{failure, run},
};
use crate::{core::instance_files::Instance, local_instances};
use std::path::Path;
use tauri::{AppHandle, State};
use time::Duration;

use crate::{
    launch_options,
    model::{
        ApiError, ContentUpdatePreviewInfo, ContentUpdatesInfo, LaunchOptionsInfo, LaunchSettings,
        ResourceKeyInfo, SavedInfo, UninstallPreviewInfo,
    },
    state::Backend,
};

/// 生成绑定实例修订号且十分钟有效的卸载计划。
#[tauri::command]
pub fn preview_uninstall(
    backend: State<'_, Backend>,
    instance_id: String,
) -> Result<UninstallPreviewInfo, ApiError> {
    backend
        .data
        .lock()
        .unwrap()
        .create_uninstall_plan(&instance_id, Duration::minutes(10))
}

/// 校验卸载计划；当前尚未支持文件删除。
#[tauri::command]
pub fn apply_uninstall(
    backend: State<'_, Backend>,
    plan_id: String,
) -> Result<SavedInfo, ApiError> {
    let data = backend.data.lock().unwrap();
    data.validate_plan(&plan_id, "uninstall", data.revisions.instances)?;
    Err(ApiError::unsupported("apply_uninstall"))
}

fn instance(backend: &Backend, id: &str) -> Result<Instance, ApiError> {
    let path = registered_instance_path(&backend.data.lock().unwrap(), id)?;
    Instance::open(&path).map_err(failure)
}

fn changed(message: String, id: String) -> SavedInfo {
    SavedInfo::changed(
        message,
        vec!["instances", "overview", "instanceMods"]
            .into_iter()
            .map(|kind| ResourceKeyInfo {
                kind: kind.into(),
                instance_id: if kind == "instanceMods" {
                    Some(id.clone())
                } else {
                    None
                },
            })
            .collect(),
        vec![id],
    )
}

/// 建立独立副本，保留选定的游戏数据。
#[tauri::command]
pub async fn clone_instance(
    app: AppHandle,
    instance_id: String,
    display_name: String,
    saves: Option<bool>,
    servers: Option<bool>,
) -> Result<SavedInfo, ApiError> {
    run(app, move |backend| {
        let source = instance(backend, &instance_id)?;
        let name = display_name.trim();
        let target = source
            .duplicate(name, saves.unwrap_or(false), servers.unwrap_or(false))
            .map_err(failure)?;
        let id = format!("local:{}", target.display());
        let root = source.versions().parent().unwrap();
        let catalog = local_instances::scan(root).map_err(failure)?;
        let mut data = backend.data.lock().unwrap();
        data.replace_instance_catalog(catalog);
        data.log("已克隆实例。");
        Ok(changed(format!("已克隆为 {name}。"), id))
    })
    .await
}

/// 输出游戏目录结构的 ZIP，已有文件不会被覆盖。
#[tauri::command]
pub async fn export_instance(
    app: AppHandle,
    instance_id: String,
    path: String,
    servers: Option<bool>,
    saves: Option<bool>,
) -> Result<SavedInfo, ApiError> {
    run(app, move |backend| {
        let source = instance(backend, &instance_id)?;
        source
            .export(
                Path::new(&path),
                saves.unwrap_or(false),
                servers.unwrap_or(false),
            )
            .map_err(failure)?;
        backend.data.lock().unwrap().log("已导出实例 ZIP。");
        Ok(SavedInfo::changed(
            format!("已导出到 {path}。"),
            vec![],
            vec![instance_id],
        ))
    })
    .await
}

/// 检查实例中由启动器管理的内容更新。
#[tauri::command]
#[allow(unused_variables)]
pub fn check_updates(
    backend: State<'_, Backend>,
    instance_id: String,
) -> Result<ContentUpdatesInfo, ApiError> {
    Err(ApiError::unsupported("check_updates"))
}

/// 为所选项目生成更新预览。
#[tauri::command]
#[allow(unused_variables)]
pub fn preview_updates(
    backend: State<'_, Backend>,
    check_id: String,
    projects: Option<Vec<String>>,
) -> Result<ContentUpdatePreviewInfo, ApiError> {
    Err(ApiError::unsupported("preview_updates"))
}

/// 按预览结果把更新加入队列。
#[tauri::command]
#[allow(unused_variables)]
pub fn apply_updates(plan_id: String) -> Result<SavedInfo, ApiError> {
    Err(ApiError::unsupported("apply_updates"))
}

/// 读取实例启动设置与继承状态。
#[tauri::command]
pub fn read_launch_options(
    backend: State<'_, Backend>,
    instance_id: String,
    request_id: Option<String>,
) -> LaunchOptionsInfo {
    let data = backend.data.lock().unwrap();
    let (settings, inherited) =
        launch_options::resolve(backend.config_dir(), &instance_id, &data.state.config);
    let display_name = data
        .state
        .instances
        .iter()
        .find(|instance| instance.id == instance_id && !instance.display_name.trim().is_empty())
        .map(|instance| instance.display_name.clone())
        .unwrap_or_else(|| instance_id.clone());
    LaunchOptionsInfo {
        request_id: request_id.unwrap_or_else(|| instance_id.clone()),
        token: format!("launch-{instance_id}"),
        instance_id,
        display_name,
        inherited,
        settings,
    }
}

/// 保存实例启动设置。
#[tauri::command]
#[allow(unused_variables)]
pub fn save_launch_options(
    backend: State<'_, Backend>,
    token: String,
    instance_id: String,
    display_name: String,
    settings: LaunchSettings,
    inherit: Option<bool>,
) -> Result<SavedInfo, ApiError> {
    let _change = backend.begin_file_change()?;
    if instance_id.trim().is_empty() {
        return Err(ApiError::validation(
            "请选择实例。",
            "instanceId",
            "实例 ID 不能为空。",
        ));
    }
    if token != format!("launch-{instance_id}") {
        return Err(ApiError::validation(
            "启动设置令牌无效。",
            "token",
            "请重新读取实例启动设置。",
        ));
    }
    let data = backend.data.lock().unwrap();
    if !data
        .state
        .instances
        .iter()
        .any(|instance| instance.id == instance_id && !instance.is_placeholder)
    {
        return Err(ApiError {
            code: "NOT_FOUND".into(),
            message: "实例不存在。".into(),
            retryable: false,
            field_errors: Default::default(),
        });
    }
    let inherit = inherit.unwrap_or(false);
    if !inherit {
        for (field, value, min, max) in [
            ("ramMb", settings.ram_mb, 512, 65536),
            ("width", settings.width, 640, 7680),
            ("height", settings.height, 480, 4320),
        ] {
            if !(min..=max).contains(&value) {
                return Err(ApiError::validation(
                    "启动设置超出范围。",
                    field,
                    format!("请输入 {min} 到 {max} 之间的值。"),
                ));
            }
        }
        crate::core::game_launch::parse_jvm_arguments(&settings.jvm_arguments).map_err(
            |error| ApiError::validation("JVM 参数无效。", "jvmArguments", error.to_string()),
        )?;
    }
    launch_options::save(
        backend.config_dir(),
        instance_id.clone(),
        (!inherit).then_some(settings),
    )
    .map_err(|error| ApiError {
        code: "IO_ERROR".into(),
        message: format!("无法保存实例启动设置：{error}"),
        retryable: true,
        field_errors: Default::default(),
    })?;
    Ok(SavedInfo::changed(
        "实例启动设置已保存。",
        vec![ResourceKeyInfo {
            kind: "instanceLaunchSettings".into(),
            instance_id: Some(instance_id.clone()),
        }],
        vec![instance_id],
    ))
}
