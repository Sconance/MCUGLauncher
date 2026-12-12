use std::{sync::Arc, time::Duration};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, async_runtime};
use tokio::sync::oneshot;

use super::{accounts::LoginSession, generated_id};
use crate::{
    core::{
        external_auth::{
            AuthType, Error, LoginResult, Profile, SourcePresetInput, ThirdPartySource, Tokens,
            normalized_public_root,
            oauth::{DeviceSession, OAuth, OAuthOptions, Poll},
            public_client,
            session::{self, ExternalSession, LoginProfiles},
            validate_authorization_url,
            yggdrasil::Yggdrasil,
        },
        microsoft::Status,
    },
    model::{ApiError, LoginSessionInfo},
    state::Backend,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ThirdPartySourceInput {
    name: String,
    api_url: String,
    auth_type: AuthType,
    #[serde(flatten)]
    preset: SourcePresetInput,
}

#[tauri::command]
pub(crate) async fn start_third_party_login(
    app: AppHandle,
    source: ThirdPartySourceInput,
    account: Option<String>,
    password: Option<String>,
) -> Result<LoginSessionInfo, ApiError> {
    let api_url = normalized_public_root(&source.api_url).map_err(login_error)?;
    let name = source.name.trim();
    if name.is_empty() {
        return Err(login_error(Error::InvalidInput));
    }
    let id = generated_id("external-auth");
    let source = ThirdPartySource {
        id: format!("{:x}", Sha256::digest(api_url.as_bytes())),
        name: name.into(),
        api_url,
        auth_type: source.auth_type,
        preset: source.preset,
    };
    let client = public_client(&source.api_url).await.map_err(login_error)?;
    match source.auth_type {
        AuthType::Yggdrasil => {
            let account = account
                .as_deref()
                .map(str::trim)
                .ok_or_else(|| login_error(Error::InvalidInput))?;
            let password = password
                .as_deref()
                .ok_or_else(|| login_error(Error::InvalidInput))?;
            let yggdrasil = Yggdrasil::with_client(source.api_url, client);
            let client_token = uuid::Uuid::new_v4().simple().to_string();
            let result = yggdrasil
                .authenticate(account, password, &client_token)
                .await
                .map_err(login_error)?;
            let needs_binding = result.selected_profile.is_none();
            match session::login_profiles(result).map_err(login_error)? {
                LoginProfiles::Selected(profile, tokens) => {
                    let (profile, tokens) = if needs_binding {
                        bind_profile(&yggdrasil, &profile, &tokens)
                            .await
                            .map_err(login_error)?
                    } else {
                        (profile, tokens)
                    };
                    let worker_app = app.clone();
                    let status = async_runtime::spawn_blocking(move || {
                        save(&worker_app, &source.id, &profile, &tokens)
                    })
                    .await
                    .map_err(|_| login_error(Error::Storage))?;
                    Ok(register(
                        &app,
                        id.clone(),
                        Arc::new(ExternalSession::finished(id, status)),
                    ))
                }
                LoginProfiles::Choices(profiles, tokens) => {
                    let (external, receiver) = ExternalSession::profiles(id.clone(), &profiles);
                    let external = Arc::new(external);
                    let initial = register(&app, id, external.clone());
                    let worker = external.clone();
                    run_worker(external, session::timeout(), async move {
                        let profile = choose(profiles, receiver).await?;
                        let (profile, tokens) = bind_profile(&yggdrasil, &profile, &tokens).await?;
                        persist(app, worker, source.id, profile, tokens).await
                    });
                    Ok(initial)
                }
            }
        }
        AuthType::OAuth => {
            let mut device = OAuth::with_client(&source, OAuthOptions::default(), client)
                .map_err(login_error)?
                .begin()
                .await
                .map_err(login_error)?;
            let authorization = device.authorization();
            let url = validate_authorization_url(&authorization.verification_uri)
                .await
                .map_err(login_error)?;
            let lifetime = session::timeout().min(Duration::from_secs(authorization.expires_in));
            let external = Arc::new(ExternalSession::authorization(
                id.clone(),
                url,
                authorization.user_code.clone(),
            ));
            let initial = register(&app, id, external.clone());
            let worker = external.clone();
            run_worker(external, lifetime, async move {
                let result = poll_device(&mut device).await?;
                let (profile, tokens) = match session::login_profiles(result)? {
                    LoginProfiles::Selected(profile, tokens) => (profile, tokens),
                    LoginProfiles::Choices(profiles, tokens) => {
                        let receiver = worker
                            .show_profiles(&profiles)
                            .ok_or(Error::SessionFinished)?;
                        (choose(profiles, receiver).await?, tokens)
                    }
                };
                persist(app, worker, source.id, profile, tokens).await
            });
            Ok(initial)
        }
    }
}

fn register(app: &AppHandle, id: String, session: Arc<ExternalSession>) -> LoginSessionInfo {
    let initial = session.status();
    let backend = app.state::<Backend>();
    let mut sessions = backend.login_sessions.lock().unwrap();
    sessions.retain(|_, item| item.retain());
    sessions.insert(id, LoginSession::External(session));
    initial
}

fn run_worker(
    session: Arc<ExternalSession>,
    lifetime: Duration,
    operation: impl Future<Output = Result<(), Error>> + Send + 'static,
) {
    async_runtime::spawn(async move {
        tokio::select! {
            biased;
            () = session.stop.notified() => {}
            result = tokio::time::timeout(lifetime, operation) => {
                match result {
                    Ok(Ok(())) => {}
                    Err(_) | Ok(Err(Error::ExpiredToken)) => session.complete(|| Status::Expired),
                    Ok(Err(error)) => session.complete(|| Status::Failed(login_error(error).into())),
                }
            }
        }
    });
}

async fn choose(
    profiles: Vec<Profile>,
    receiver: oneshot::Receiver<String>,
) -> Result<Profile, Error> {
    let id = receiver.await.map_err(|_| Error::SessionFinished)?;
    profiles
        .into_iter()
        .find(|profile| profile.id == id)
        .ok_or(Error::InvalidInput)
}

async fn bind_profile(
    yggdrasil: &Yggdrasil,
    profile: &Profile,
    tokens: &Tokens,
) -> Result<(Profile, Tokens), Error> {
    let client_token = tokens
        .client_token
        .as_deref()
        .ok_or(Error::InvalidResponse)?;
    let result = yggdrasil
        .refresh(&tokens.access_token, client_token, Some(profile))
        .await?;
    let selected = result.selected_profile.ok_or(Error::InvalidResponse)?;
    let requested = uuid::Uuid::parse_str(&profile.id).map_err(|_| Error::InvalidResponse)?;
    if uuid::Uuid::parse_str(&selected.id).ok() != Some(requested) {
        return Err(Error::InvalidResponse);
    }
    Ok((selected, result.tokens))
}

async fn poll_device(device: &mut DeviceSession) -> Result<LoginResult, Error> {
    loop {
        match device.poll().await {
            Ok(Poll::Authorized(result)) => return Ok(*result),
            Ok(
                Poll::Wait { retry_after }
                | Poll::Pending { retry_after }
                | Poll::SlowDown { retry_after },
            ) => {
                tokio::time::sleep(retry_after.min(session::timeout())).await;
            }
            // DeviceSession applies exponential backoff after network failures.
            Err(Error::Network) => {}
            Err(error) => return Err(error),
        }
    }
}

async fn persist(
    app: AppHandle,
    session: Arc<ExternalSession>,
    source_id: String,
    profile: Profile,
    tokens: Tokens,
) -> Result<(), Error> {
    async_runtime::spawn_blocking(move || {
        session.complete(|| save(&app, &source_id, &profile, &tokens))
    })
    .await
    .map_err(|_| Error::Storage)
}

fn save(app: &AppHandle, source_id: &str, profile: &Profile, tokens: &Tokens) -> Status {
    match session::account(source_id, profile).and_then(|account| {
        app.state::<Backend>()
            .save_external_account(account, tokens)
    }) {
        Ok(id) => Status::Succeeded(id),
        Err(error) => Status::Failed(error.into()),
    }
}

fn login_error(error: Error) -> ApiError {
    let (code, message, retryable) = match error {
        Error::InvalidInput => (
            "VALIDATION_ERROR",
            "外置登录参数无效，来源必须为公网 HTTPS 地址。",
            false,
        ),
        Error::InvalidCredentials | Error::AccessDenied | Error::OAuthRejected => (
            "AUTH_REQUIRED",
            "外置登录未获授权，请检查账号、密码或授权状态。",
            false,
        ),
        Error::Network | Error::RateLimited | Error::ServiceUnavailable => (
            "NETWORK_ERROR",
            "暂时无法连接外置登录服务，请稍后重试。",
            true,
        ),
        Error::Storage => ("IO_ERROR", "无法保存外置账号。", true),
        _ => (
            "INTERNAL_ERROR",
            "外置登录服务返回无效的认证结果或缺少 Minecraft 角色。",
            false,
        ),
    };
    ApiError {
        code: code.into(),
        message: message.into(),
        retryable,
        field_errors: Default::default(),
    }
}
