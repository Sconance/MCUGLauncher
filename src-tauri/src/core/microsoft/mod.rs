mod auth;
mod session;
pub(crate) mod store;
mod xbox;

use std::time::Duration;

use reqwest::{
    StatusCode,
    blocking::{Client, RequestBuilder, Response},
};
use serde::de::DeserializeOwned;

pub(crate) use auth::request_device_code;
pub(crate) use session::{Session, Status};
use store::{AccountRecord, CredentialStore, MinecraftToken};

use crate::core::game_launch::PlayerProfile;

#[derive(Debug)]
pub(crate) struct Error {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<&Error> for crate::model::ApiError {
    fn from(error: &Error) -> Self {
        Self {
            code: error.code.into(),
            message: error.message.clone(),
            retryable: error.retryable,
            field_errors: Default::default(),
        }
    }
}

impl Error {
    pub fn auth(message: impl Into<String>) -> Self {
        Self {
            code: "AUTH_REQUIRED",
            message: message.into(),
            retryable: false,
        }
    }

    pub fn storage(message: &str) -> Self {
        Self {
            code: "IO_ERROR",
            message: message.into(),
            retryable: true,
        }
    }

    fn network(message: &str) -> Self {
        Self {
            code: "NETWORK_ERROR",
            message: message.into(),
            retryable: true,
        }
    }

    fn invalid_response(service: &str) -> Self {
        Self::network(&format!("{service} 返回了无法识别的响应。"))
    }

    fn http(service: &str, status: StatusCode) -> Self {
        let message = format!("{service} 请求失败（HTTP {}）。", status.as_u16());
        if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
            Self::network(&message)
        } else {
            Self::auth(message)
        }
    }
}

pub(crate) fn client() -> Result<Client, Error> {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| Error::network("无法初始化微软登录网络客户端。"))
}

fn send(request: RequestBuilder) -> Result<Response, Error> {
    request
        .send()
        .map_err(|_| Error::network("无法连接微软或 Minecraft 登录服务。"))
}

fn decode<T: DeserializeOwned>(response: Response, service: &str) -> Result<T, Error> {
    if !response.status().is_success() {
        return Err(Error::http(service, response.status()));
    }
    response
        .json()
        .map_err(|_| Error::invalid_response(service))
}

pub(crate) struct Login {
    pub account: AccountRecord,
    refresh_token: String,
    minecraft: MinecraftToken,
}

impl Login {
    // The caller holds the account lock across credentials and metadata updates.
    pub fn save_credentials(&self, store: &CredentialStore) -> Result<(), Error> {
        store.write_minecraft(&self.account.id, &self.minecraft)?;
        store.write_refresh(&self.account.id, &self.refresh_token)
    }
}

pub(crate) fn resolve_profile(
    store: &CredentialStore,
    account: &crate::model::AccountInfo,
) -> Result<PlayerProfile, Error> {
    let uuid = store::uuid(account)?.to_owned();
    let token = cached_or_refresh(
        store,
        &account.id,
        || store.read_minecraft(&account.id),
        || {
            let refresh = store.read_refresh(&account.id)?;
            let client = client()?;
            let tokens = auth::refresh(&client, &refresh)?;
            if let Some(rotated) = tokens.refresh_token.filter(|token| !token.is_empty()) {
                // Save a rotated token even if an Xbox or Minecraft request fails later.
                store.write_refresh(&account.id, &rotated)?;
            }
            let minecraft = xbox::exchange(&client, &tokens.access_token, &|| Ok(()))?;
            store.write_minecraft(&account.id, &minecraft)?;
            Ok(minecraft)
        },
    )?;
    Ok(PlayerProfile {
        name: account.player.clone(),
        uuid,
        access_token: token.access_token,
        user_type: "msa".into(),
    })
}

pub(crate) fn fetch_cape(
    store: &CredentialStore,
    account: &crate::model::AccountInfo,
) -> Result<Option<String>, Error> {
    let player = resolve_profile(store, account)?;
    let profile = xbox::profile(&client()?, &player.access_token)?;
    if !profile.id.eq_ignore_ascii_case(&player.uuid) {
        return Err(Error::invalid_response("Minecraft 角色"));
    }
    Ok(profile.active_cape())
}

fn cached_or_refresh(
    store: &CredentialStore,
    id: &str,
    read: impl FnOnce() -> Result<Option<MinecraftToken>, Error>,
    refresh: impl FnOnce() -> Result<MinecraftToken, Error>,
) -> Result<MinecraftToken, Error> {
    store.with_account(id, || match read()? {
        Some(token) if token.is_valid() => Ok(token),
        _ => refresh(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Barrier, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn concurrent_launches_share_one_refresh() {
        let store = CredentialStore::new(std::path::Path::new("."));
        let token = Mutex::new(None);
        let gate = Barrier::new(8);
        let refreshes = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    gate.wait();
                    let result = cached_or_refresh(
                        &store,
                        "account",
                        || {
                            Ok(token.lock().unwrap().as_ref().map(|value: &String| {
                                MinecraftToken::new(value.clone(), 60).unwrap()
                            }))
                        },
                        || {
                            refreshes.fetch_add(1, Ordering::SeqCst);
                            *token.lock().unwrap() = Some("minecraft".into());
                            MinecraftToken::new("minecraft".into(), 60)
                        },
                    )
                    .unwrap();
                    assert_eq!(result.access_token, "minecraft");
                });
            }
        });
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);
    }
}
