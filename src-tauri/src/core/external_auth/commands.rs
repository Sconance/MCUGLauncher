//! Integration must register these operations in lib.rs and kernel.rs METHODS,
//! and synchronize the SDK and buildtool. These functions use a caller-provided
//! configuration directory and device sessions are owned by the caller.

use std::path::Path;

use super::{
    AuthType, Error, LoginResult, SourcePresetInput, ThirdPartySource,
    oauth::{DeviceSession, OAuth, OAuthOptions, Poll},
    store,
    yggdrasil::Yggdrasil,
};

pub(crate) fn list_third_party_sources(config_dir: &Path) -> Result<Vec<ThirdPartySource>, Error> {
    store::list(config_dir)
}

pub(crate) fn add_third_party_source(
    config_dir: &Path,
    name: &str,
    api_url: &str,
    auth_type: AuthType,
    preset: Option<SourcePresetInput>,
) -> Result<ThirdPartySource, Error> {
    store::add(config_dir, name, api_url, auth_type, preset)
}

pub(crate) fn update_third_party_source(
    config_dir: &Path,
    id: &str,
    name: Option<&str>,
    api_url: Option<&str>,
    preset: Option<SourcePresetInput>,
) -> Result<ThirdPartySource, Error> {
    store::update(config_dir, id, name, api_url, preset)
}

pub(crate) fn remove_third_party_source(config_dir: &Path, id: &str) -> Result<(), Error> {
    store::remove(config_dir, id)
}

pub(crate) enum LoginInput<'a> {
    Password { account: &'a str, password: &'a str },
    DeviceCode(OAuthOptions),
}

pub(crate) enum LoginStart {
    Authenticated(Box<LoginResult>),
    DeviceCode(Box<DeviceSession>),
}

pub(crate) async fn start_third_party_login(
    config_dir: &Path,
    source_id: &str,
    input: LoginInput<'_>,
) -> Result<LoginStart, Error> {
    let source = list_third_party_sources(config_dir)?
        .into_iter()
        .find(|source| source.id == source_id)
        .ok_or(Error::SourceNotFound)?;
    match (source.auth_type, input) {
        (AuthType::Yggdrasil, LoginInput::Password { account, password }) => {
            let client_token = uuid::Uuid::new_v4().simple().to_string();
            let result = Yggdrasil::new(&source.api_url)?
                .authenticate(account, password, &client_token)
                .await?;
            Ok(LoginStart::Authenticated(Box::new(result)))
        }
        (AuthType::OAuth, LoginInput::DeviceCode(options)) => {
            let session = OAuth::new(&source, options)?.begin().await?;
            Ok(LoginStart::DeviceCode(Box::new(session)))
        }
        _ => Err(Error::InvalidInput),
    }
}

pub(crate) async fn poll_third_party_login(session: &mut DeviceSession) -> Result<Poll, Error> {
    session.poll().await
}
