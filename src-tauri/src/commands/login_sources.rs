use tauri::State;

use crate::{
    core::external_auth::{self, AuthType, Error, ThirdPartySource, commands},
    model::{ApiError, LoginSourceAuthType, LoginSourceInfo, SavedInfo, SourcePresetInput},
    state::Backend,
};

#[tauri::command]
pub(crate) fn list_login_sources(
    backend: State<'_, Backend>,
) -> Result<Vec<LoginSourceInfo>, ApiError> {
    commands::list_third_party_sources(backend.config_dir())
        .map(|sources| sources.into_iter().map(source_info).collect())
        .map_err(source_error)
}

#[tauri::command]
pub(crate) fn add_login_source(
    backend: State<'_, Backend>,
    name: String,
    api_url: String,
    auth_type: String,
    preset: Option<SourcePresetInput>,
) -> Result<LoginSourceInfo, ApiError> {
    let auth_type = match auth_type.as_str() {
        "yggdrasil" => AuthType::Yggdrasil,
        "oauth" => AuthType::OAuth,
        _ => {
            return Err(ApiError::validation(
                "登录来源认证类型无效。",
                "authType",
                "必须为 yggdrasil 或 oauth。",
            ));
        }
    };
    commands::add_third_party_source(
        backend.config_dir(),
        &name,
        &api_url,
        auth_type,
        preset.map(store_preset),
    )
    .map(source_info)
    .map_err(source_error)
}

#[tauri::command]
pub(crate) fn update_login_source(
    backend: State<'_, Backend>,
    id: String,
    name: Option<String>,
    api_url: Option<String>,
    preset: Option<SourcePresetInput>,
) -> Result<LoginSourceInfo, ApiError> {
    commands::update_third_party_source(
        backend.config_dir(),
        &id,
        name.as_deref(),
        api_url.as_deref(),
        preset.map(store_preset),
    )
    .map(source_info)
    .map_err(source_error)
}

#[tauri::command]
pub(crate) fn remove_login_source(
    backend: State<'_, Backend>,
    id: String,
) -> Result<SavedInfo, ApiError> {
    commands::remove_third_party_source(backend.config_dir(), &id).map_err(source_error)?;
    Ok(SavedInfo::changed("登录来源已移除。", vec![], vec![id]))
}

fn source_info(source: ThirdPartySource) -> LoginSourceInfo {
    LoginSourceInfo {
        id: source.id,
        name: source.name,
        api_url: source.api_url,
        auth_type: match source.auth_type {
            AuthType::Yggdrasil => LoginSourceAuthType::Yggdrasil,
            AuthType::OAuth => LoginSourceAuthType::Oauth,
        },
        client_id: source.preset.client_id,
        scope: source.preset.scope,
        device_code_path: source.preset.device_code_path,
        token_path: source.preset.token_path,
    }
}

fn store_preset(preset: SourcePresetInput) -> external_auth::SourcePresetInput {
    external_auth::SourcePresetInput {
        client_id: preset.client_id,
        scope: preset.scope,
        device_code_path: preset.device_code_path,
        token_path: preset.token_path,
    }
}

fn source_error(error: Error) -> ApiError {
    let (code, message, retryable) = match error {
        Error::InvalidInput => ("VALIDATION_ERROR", "登录来源参数无效。", false),
        Error::SourceNotFound => ("NOT_FOUND", "登录来源不存在。", false),
        Error::InvalidStore => ("IO_ERROR", "登录来源配置文件无效。", false),
        Error::Storage => ("IO_ERROR", "无法读取或保存登录来源。", true),
        _ => ("INTERNAL_ERROR", "无法处理登录来源。", false),
    };
    ApiError {
        code: code.into(),
        message: message.into(),
        retryable,
        field_errors: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};
    use tauri::{
        WebviewWindow, WebviewWindowBuilder,
        ipc::{CallbackFn, InvokeBody},
        test::{
            INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
        },
        webview::InvokeRequest,
    };

    use super::*;

    fn with_ipc(run: impl FnOnce(&WebviewWindow<MockRuntime>, &std::path::Path)) {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("game");
        fs::create_dir(&game_dir).unwrap();
        let config_dir = temp.path().join("config");
        let backend = Backend::open(config_dir.clone(), || Ok(game_dir)).unwrap();
        let app = mock_builder()
            .manage(backend)
            .invoke_handler(tauri::generate_handler![
                list_login_sources,
                add_login_source,
                update_login_source,
                remove_login_source,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        run(&webview, &config_dir.join("login-sources.json"));
    }

    fn invoke(
        webview: &WebviewWindow<MockRuntime>,
        cmd: &str,
        args: Value,
    ) -> Result<Value, Value> {
        get_ipc_response(
            webview,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "http://tauri.localhost".parse().unwrap(),
                body: InvokeBody::Json(args),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
        .map(|response| response.deserialize().unwrap())
    }

    #[test]
    fn login_sources_crud_round_trips_through_ipc() {
        with_ipc(|webview, path| {
            assert_eq!(
                invoke(webview, "list_login_sources", json!({})),
                Ok(json!([]))
            );
            assert!(!path.exists());

            let added = invoke(
                webview,
                "add_login_source",
                json!({
                    "name": " Example ", "apiUrl": "https://example.com/auth/", "authType": "oauth",
                    "preset": {
                        "clientId": " launcher ", "scope": "openid",
                        "deviceCodePath": "/device", "tokenPath": "/token"
                    }
                }),
            )
            .unwrap();
            let id = added["id"].as_str().unwrap();
            assert_eq!(
                added,
                json!({
                    "id": id, "name": "Example", "apiUrl": "https://example.com/auth", "authType": "oauth",
                    "clientId": "launcher", "scope": "openid", "deviceCodePath": "/device", "tokenPath": "/token"
                })
            );
            assert_eq!(
                invoke(webview, "list_login_sources", json!({})),
                Ok(json!([added]))
            );

            let renamed = invoke(
                webview,
                "update_login_source",
                json!({
                    "id": id, "name": "Renamed"
                }),
            )
            .unwrap();
            assert_eq!(renamed["clientId"], "launcher");

            let updated = invoke(
                webview,
                "update_login_source",
                json!({
                    "id": id, "apiUrl": "https://example.org/auth/", "preset": {}
                }),
            )
            .unwrap();
            assert_eq!(
                updated,
                json!({
                    "id": id, "name": "Renamed", "apiUrl": "https://example.org/auth", "authType": "oauth"
                })
            );
            assert_eq!(
                invoke(webview, "list_login_sources", json!({})),
                Ok(json!([updated]))
            );

            let removed = invoke(webview, "remove_login_source", json!({"id": id})).unwrap();
            assert_eq!(removed["entityIds"], json!([id]));
            assert_eq!(
                invoke(webview, "list_login_sources", json!({})),
                Ok(json!([]))
            );
        });
    }

    #[test]
    fn login_sources_reject_invalid_inputs_without_writing() {
        with_ipc(|webview, path| {
            for (name, url, kind, preset) in [
                (" ", "https://example.com", "oauth", json!(null)),
                ("Example", "file:///local", "oauth", json!(null)),
                ("Example", "https://example.com", "unknown", json!(null)),
                (
                    "Example",
                    "https://example.com",
                    "oauth",
                    json!({"tokenPath": "../token"}),
                ),
            ] {
                let error = invoke(
                    webview,
                    "add_login_source",
                    json!({
                        "name": name, "apiUrl": url, "authType": kind, "preset": preset
                    }),
                )
                .unwrap_err();
                assert_eq!(error["code"], "VALIDATION_ERROR");
            }
            for command in ["update_login_source", "remove_login_source"] {
                let error = invoke(webview, command, json!({"id": "missing"})).unwrap_err();
                assert_eq!(error["code"], "NOT_FOUND");
            }
            assert!(!path.exists());
        });
    }

    #[test]
    fn login_sources_read_and_update_legacy_files_without_presets() {
        with_ipc(|webview, path| {
            let legacy = json!({
                "id": "legacy", "name": "Old source", "apiUrl": "http://example.com/auth", "authType": "yggdrasil"
            });
            fs::write(
                path,
                json!({"schemaVersion": 1, "sources": [legacy]}).to_string(),
            )
            .unwrap();
            assert_eq!(
                invoke(webview, "list_login_sources", json!({})),
                Ok(json!([legacy]))
            );

            let updated = invoke(
                webview,
                "update_login_source",
                json!({
                    "id": "legacy", "name": "New name"
                }),
            )
            .unwrap();
            assert_eq!(
                updated,
                json!({
                    "id": "legacy", "name": "New name", "apiUrl": "http://example.com/auth", "authType": "yggdrasil"
                })
            );
            let stored: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            assert_eq!(stored, json!({"schemaVersion": 1, "sources": [updated]}));
        });
    }
}
