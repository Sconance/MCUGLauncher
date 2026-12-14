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
    preview(&backend, &instance_id)
}

fn preview(backend: &Backend, id: &str) -> Result<UninstallPreviewInfo, ApiError> {
    let _change = backend.begin_file_change()?;
    let source = instance(backend, id)?;
    source.ensure_removable().map_err(failure)?;
    let fingerprint = source.fingerprint().map_err(failure)?;
    let mut plan = backend.data.lock().unwrap().create_uninstall_plan(
        id,
        fingerprint,
        Duration::minutes(10),
    )?;
    plan.paths = vec![crate::core::paths::display_path(&source.version)];
    plan.shared = source.game != source.version;
    plan.notice = "仅将版本目录移至游戏目录下的 .mcugl-trash，保留共享数据。".into();
    Ok(plan)
}

#[tauri::command]
pub async fn apply_uninstall(app: AppHandle, plan_id: String) -> Result<SavedInfo, ApiError> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    run(app.clone(),move|backend|uninstall(backend,&plan_id,|path|{
        app.dialog().message(format!("确认将以下版本目录及其中的文件移入 .mcugl-trash？\n{path}\n共享目录中的文件将保留。"))
            .title("确认卸载实例").kind(MessageDialogKind::Warning).buttons(MessageDialogButtons::OkCancel).blocking_show()
    })).await
}

fn uninstall(
    backend: &Backend,
    plan_id: &str,
    confirm: impl FnOnce(&str) -> bool,
) -> Result<SavedInfo, ApiError> {
    let id = {
        let data = backend.data.lock().unwrap();
        data.validate_plan(plan_id, "uninstall", data.revisions.instances)?
            .target_id
            .clone()
    };
    let source = instance(backend, &id)?;
    if !confirm(&crate::core::paths::display_path(&source.version)) {
        backend.data.lock().unwrap().plans.remove(plan_id);
        return Ok(SavedInfo::changed("已取消卸载。", vec![], vec![]));
    }
    let source = instance(backend, &id)?;
    source.ensure_removable().map_err(failure)?;
    let fingerprint = source.fingerprint().map_err(failure)?;
    let mut data = backend.data.lock().unwrap();
    let plan = data.validate_plan(plan_id, "uninstall", data.revisions.instances)?;
    if plan.fingerprint != fingerprint {
        return Err(super::mod_download::error(
            "CONFLICT",
            "版本配置已变更，请重新预览。",
        ));
    }
    let target = source.quarantine().map_err(failure)?;
    let result = (|| {
        let catalog =
            local_instances::scan(source.versions().parent().unwrap()).map_err(failure)?;
        let mut config = data.state.config.clone();
        config.retain_instance_selection(&catalog);
        if data.state.config.selected_instance_id != config.selected_instance_id {
            backend.write_config(&mut data, config)?;
            data.touch(crate::runtime::StateResource::Settings);
        }
        data.replace_instance_catalog(catalog);
        Ok::<(), ApiError>(())
    })();
    if let Err(e) = result {
        crate::core::paths::rename_noclobber(&target, &source.version).map_err(|rollback| {
            super::mod_download::error(
                "IO_ERROR",
                format!("无法回滚：{rollback}，文件保留于 {}", target.display()),
            )
        })?;
        return Err(e);
    }
    data.plans.remove(plan_id);
    data.names.remove(&id);
    let warning = if launch_options::save(backend.config_dir(), id.clone(), None, None).is_err() {
        "（旧启动设置未能清除）"
    } else {
        ""
    };
    data.log("已将实例移至回收目录。");
    Ok(changed(
        format!(
            "已移至 {}{warning}",
            crate::core::paths::display_path(&target)
        ),
        id,
    ))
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
        let (mut settings, inherited) =
            launch_options::resolve(backend.config_dir(), &instance_id, &data.state.config);
        if !servers.unwrap_or(false) {
            settings.server.clear();
        }
        let copied = launch_options::save(
            backend.config_dir(),
            id.clone(),
            (!inherited).then_some(settings),
            None,
        );
        data.names.remove(&id);
        data.replace_instance_catalog(catalog);
        data.log("已克隆实例。");
        if let Err(e) = copied {
            return Ok(changed(
                format!("已克隆为 {name}，但未能复制启动设置：{e}"),
                id,
            ));
        }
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
    let display_name = display_name.trim();
    if display_name.is_empty()
        || display_name.chars().count() > 120
        || display_name.chars().any(char::is_control)
    {
        return Err(ApiError::validation(
            "实例显示名无效。",
            "displayName",
            "请输入 1–120 个可见字符。",
        ));
    }
    let mut data = backend.data.lock().unwrap();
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
        Some(display_name),
    )
    .map_err(|error| ApiError {
        code: "IO_ERROR".into(),
        message: format!("无法保存实例启动设置：{error}"),
        retryable: true,
        field_errors: Default::default(),
    })?;
    data.names
        .insert(instance_id.clone(), display_name.to_owned());
    if let Some(item) = data
        .state
        .instances
        .iter_mut()
        .find(|i| i.id == instance_id)
    {
        item.display_name = display_name.to_owned();
    }
    data.touch(crate::runtime::StateResource::Instances);
    Ok(SavedInfo::changed(
        "实例启动设置已保存。",
        vec![
            ResourceKeyInfo {
                kind: "instances".into(),
                instance_id: None,
            },
            ResourceKeyInfo {
                kind: "instanceLaunchSettings".into(),
                instance_id: Some(instance_id.clone()),
            },
        ],
        vec![instance_id],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn uninstall_checks_dependencies_confirmation_and_disk_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        let dir = game.join("versions/base");
        fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("base.json");
        fs::write(&manifest, r#"{"id":"base"}"#).unwrap();
        fs::create_dir(game.join("saves")).unwrap();
        let config = tmp.path().join("config");
        let open = || Backend::open(config.clone(), || Ok(game.clone())).unwrap();
        let backend = open();
        let id = backend.data.lock().unwrap().state.instances[0].id.clone();
        backend
            .select_instance(&mut backend.data.lock().unwrap(), &id)
            .unwrap();
        let guard = backend.begin_file_change().unwrap();
        assert_eq!(preview(&backend, &id).unwrap_err().code, "BUSY");
        drop(guard);
        launch_options::save(&config, id.clone(), None, Some("自定义名称")).unwrap();
        assert_eq!(
            open().data.lock().unwrap().state.instances[0].display_name,
            "自定义名称"
        );
        let plan = preview(&backend, &id).unwrap();
        assert!(plan.shared);
        uninstall(&backend, &plan.plan_id, |_| false).unwrap();
        assert!(manifest.exists());
        assert!(uninstall(&backend, &plan.plan_id, |_| true).is_err());
        let plan = preview(&backend, &id).unwrap();
        fs::write(&manifest, r#"{"id":"base","type":"release"}"#).unwrap();
        assert_eq!(
            uninstall(&backend, &plan.plan_id, |_| true)
                .unwrap_err()
                .code,
            "CONFLICT"
        );
        let child = game.join("versions/child");
        fs::create_dir(&child).unwrap();
        fs::write(
            child.join("child.json"),
            r#"{"id":"child","inheritsFrom":"base"}"#,
        )
        .unwrap();
        assert!(preview(&backend, &id).is_err());
        fs::write(child.join("child.json"), r#"{"id":"child"}"#).unwrap();
        let plan = preview(&backend, &id).unwrap();
        uninstall(&backend, &plan.plan_id, |_| true).unwrap();
        assert!(!dir.exists());
        assert!(!launch_options::names(&config).contains_key(&id));
        assert!(game.join("saves").is_dir());
        let trash = fs::read_dir(game.join(".mcugl-trash"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(trash.join("base/base.json").is_file());
        assert!(
            open()
                .data
                .lock()
                .unwrap()
                .state
                .selected_instance_id
                .is_none()
        );
        assert!(uninstall(&backend, &plan.plan_id, |_| true).is_err());
    }
}
