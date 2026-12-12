//! Standalone third-party authentication. No launcher state is initialized here.
#![allow(dead_code)]

pub(crate) mod commands;
pub(crate) mod injector;
pub(crate) mod launch;
pub(crate) mod oauth;
mod public_url;
pub(crate) mod session;
mod store;

pub(crate) use public_url::{normalized_public_root, public_client, validate_authorization_url};
pub(crate) mod yggdrasil;

use std::time::Duration;

use reqwest::{Client, RequestBuilder, Url};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub(crate) use super::microsoft::store::source_id;
pub(crate) use store::{AuthType, SourcePresetInput, ThirdPartySource};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error {
    InvalidInput,
    InvalidStore,
    SourceNotFound,
    Storage,
    InvalidCredentials,
    RateLimited,
    ServiceUnavailable,
    Network,
    InvalidResponse,
    Http(u16),
    AccessDenied,
    ExpiredToken,
    OAuthRejected,
    SessionFinished,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub properties: Vec<ProfileProperty>,
}

#[derive(Deserialize)]
pub(crate) struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Tokens {
    pub access_token: String,
    pub client_token: Option<String>,
    pub refresh_token: Option<String>,
    pub token_type: Option<String>,
    pub expires_in: Option<u64>,
    pub scope: Option<String>,
}

pub(crate) struct LoginResult {
    pub tokens: Tokens,
    pub selected_profile: Option<Profile>,
    pub available_profiles: Vec<Profile>,
}

fn client() -> Result<Client, Error> {
    Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| Error::Network)
}

fn http_url(value: &str) -> Result<Url, Error> {
    let url = Url::parse(value.trim()).map_err(|_| Error::InvalidInput)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::InvalidInput);
    }
    Ok(url)
}

fn normalize_root(value: &str) -> Result<String, Error> {
    let url = http_url(value)?;
    if url.query().is_some() || url.fragment().is_some() {
        return Err(Error::InvalidInput);
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn endpoint(root: &str, path: &str) -> Result<Url, Error> {
    // Append to the configured API prefix, keeping credentials on the same origin.
    let path = endpoint_path(path)?;
    http_url(&format!("{}/{path}", normalize_root(root)?))
}

fn endpoint_path(path: &str) -> Result<&str, Error> {
    let path = path.strip_prefix('/').unwrap_or(path);
    if path.is_empty()
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-._~".contains(&b))
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(Error::InvalidInput);
    }
    Ok(path)
}

async fn send(request: RequestBuilder) -> Result<reqwest::Response, Error> {
    request.send().await.map_err(|_| Error::Network)
}

async fn body(response: reqwest::Response) -> Result<Vec<u8>, Error> {
    Ok(response.bytes().await.map_err(|_| Error::Network)?.to_vec())
}

fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)
}

fn check_status(status: u16) -> Result<(), Error> {
    match status {
        200..=299 => Ok(()),
        403 => Err(Error::InvalidCredentials),
        429 => Err(Error::RateLimited),
        500..=599 => Err(Error::ServiceUnavailable),
        _ => Err(Error::Http(status)),
    }
}

#[cfg(test)]
mod tests;
