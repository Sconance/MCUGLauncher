use std::time::{Duration, Instant};

use reqwest::{Client, Url};

use super::{
    Deserialize, Error, LoginResult, ThirdPartySource, Tokens, body, client, decode, endpoint,
    http_url, send, store::nonempty_trimmed,
};

#[derive(Default)]
pub(crate) struct OAuthOptions {
    pub client_id: Option<String>,
    pub scope: Option<String>,
    pub device_authorization_path: Option<String>,
    pub token_path: Option<String>,
}

pub(crate) struct OAuth {
    client: Client,
    client_id: String,
    scope: Option<String>,
    device_endpoint: Url,
    token_endpoint: Url,
}

#[derive(Deserialize)]
pub(crate) struct DeviceAuthorization {
    device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    #[serde(default = "default_interval")]
    pub interval: u64,
    pub expires_in: u64,
}

fn default_interval() -> u64 {
    5
}

pub(crate) struct DeviceSession {
    authorization: DeviceAuthorization,
    oauth: OAuth,
    started: Instant,
    last_attempt: Instant,
    interval: Duration,
    finished: bool,
}

pub(crate) enum Poll {
    Wait { retry_after: Duration },
    Pending { retry_after: Duration },
    SlowDown { retry_after: Duration },
    Authorized(Box<LoginResult>),
}

pub(super) enum TokenResponse {
    Pending,
    SlowDown,
    Authorized(Box<LoginResult>),
}

impl OAuth {
    pub fn new(source: &ThirdPartySource, options: OAuthOptions) -> Result<Self, Error> {
        Self::with_client(source, options, client()?)
    }

    pub fn with_client(
        source: &ThirdPartySource,
        options: OAuthOptions,
        client: Client,
    ) -> Result<Self, Error> {
        let root = &source.api_url;
        let preset = &source.preset;
        let client_id = options
            .client_id
            .as_deref()
            .or(preset.client_id.as_deref())
            .ok_or(Error::InvalidInput)?;
        Ok(Self {
            client,
            client_id: nonempty_trimmed(client_id)?,
            scope: options.scope.or_else(|| preset.scope.clone()),
            device_endpoint: endpoint(
                root,
                options
                    .device_authorization_path
                    .as_deref()
                    .or(preset.device_code_path.as_deref())
                    .unwrap_or("device_authorization"),
            )?,
            token_endpoint: endpoint(
                root,
                options
                    .token_path
                    .as_deref()
                    .or(preset.token_path.as_deref())
                    .unwrap_or("token"),
            )?,
        })
    }

    pub async fn begin(self) -> Result<DeviceSession, Error> {
        let mut fields = vec![("client_id", self.client_id.as_str())];
        if let Some(scope) = &self.scope {
            fields.push(("scope", scope));
        }
        let response = send(self.client.post(self.device_endpoint.clone()).form(&fields)).await?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(oauth_error(status, &body(response).await?));
        }
        let authorization = parse_device(&body(response).await?)?;
        let started = Instant::now();
        Ok(DeviceSession {
            interval: Duration::from_secs(authorization.interval),
            authorization,
            oauth: self,
            started,
            last_attempt: started,
            finished: false,
        })
    }

    async fn token(
        &self,
        fields: &[(&str, &str)],
        previous_refresh: Option<&str>,
    ) -> Result<TokenResponse, Error> {
        let response = send(self.client.post(self.token_endpoint.clone()).form(fields)).await?;
        let status = response.status().as_u16();
        parse_token(status, &body(response).await?, previous_refresh)
    }

    pub async fn refresh(&self, refresh_token: &str) -> Result<LoginResult, Error> {
        if refresh_token.is_empty() {
            return Err(Error::InvalidInput);
        }
        let mut fields = vec![
            ("grant_type", "refresh_token"),
            ("client_id", self.client_id.as_str()),
            ("refresh_token", refresh_token),
        ];
        if let Some(scope) = &self.scope {
            fields.push(("scope", scope));
        }
        match self.token(&fields, Some(refresh_token)).await? {
            TokenResponse::Authorized(result) => Ok(*result),
            _ => Err(Error::InvalidResponse),
        }
    }
}

impl DeviceSession {
    pub fn authorization(&self) -> &DeviceAuthorization {
        &self.authorization
    }

    pub async fn poll(&mut self) -> Result<Poll, Error> {
        self.check_active()?;
        let remaining = self.interval.saturating_sub(self.last_attempt.elapsed());
        if !remaining.is_zero() {
            return Ok(Poll::Wait {
                retry_after: remaining,
            });
        }
        self.last_attempt = Instant::now();
        let result = self
            .oauth
            .token(
                &[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("client_id", &self.oauth.client_id),
                    ("device_code", &self.authorization.device_code),
                ],
                None,
            )
            .await;
        self.apply_poll_result(result)
    }

    fn check_active(&mut self) -> Result<(), Error> {
        if self.finished {
            return Err(Error::SessionFinished);
        }
        if self.started.elapsed() >= Duration::from_secs(self.authorization.expires_in) {
            self.finished = true;
            return Err(Error::ExpiredToken);
        }
        Ok(())
    }

    fn apply_poll_result(&mut self, result: Result<TokenResponse, Error>) -> Result<Poll, Error> {
        match result {
            Ok(TokenResponse::Pending) => Ok(Poll::Pending {
                retry_after: self.interval,
            }),
            Ok(TokenResponse::SlowDown) => {
                self.interval = self.interval.saturating_add(Duration::from_secs(5));
                Ok(Poll::SlowDown {
                    retry_after: self.interval,
                })
            }
            Ok(TokenResponse::Authorized(result)) => {
                self.finished = true;
                Ok(Poll::Authorized(result))
            }
            Err(error @ Error::Network) => {
                self.interval = self.interval.saturating_mul(2);
                Err(error)
            }
            Err(error) => {
                self.finished = true;
                Err(error)
            }
        }
    }
}

pub(super) fn parse_device(bytes: &[u8]) -> Result<DeviceAuthorization, Error> {
    let device: DeviceAuthorization = decode(bytes)?;
    if device.device_code.is_empty()
        || device.user_code.is_empty()
        || device.expires_in == 0
        || device.interval == 0
    {
        return Err(Error::InvalidResponse);
    }
    http_url(&device.verification_uri).map_err(|_| Error::InvalidResponse)?;
    if let Some(url) = &device.verification_uri_complete {
        http_url(url).map_err(|_| Error::InvalidResponse)?;
    }
    Ok(device)
}

#[derive(Deserialize)]
struct Rejection {
    error: String,
}

fn oauth_error(status: u16, bytes: &[u8]) -> Error {
    if matches!(status, 400 | 401 | 403) {
        return match decode::<Rejection>(bytes) {
            Ok(rejection) => match rejection.error.as_str() {
                "access_denied" => Error::AccessDenied,
                "expired_token" => Error::ExpiredToken,
                _ => Error::OAuthRejected,
            },
            Err(error) => error,
        };
    }
    match status {
        429 => Error::RateLimited,
        500..=599 => Error::ServiceUnavailable,
        _ => Error::Http(status),
    }
}

pub(super) fn parse_token(
    status: u16,
    bytes: &[u8],
    previous_refresh: Option<&str>,
) -> Result<TokenResponse, Error> {
    #[derive(Deserialize)]
    struct Response {
        access_token: String,
        token_type: String,
        refresh_token: Option<String>,
        expires_in: Option<u64>,
        scope: Option<String>,
        #[serde(default, alias = "selected_profile")]
        selected_profile: Option<super::Profile>,
        #[serde(default, alias = "available_profiles")]
        available_profiles: Vec<super::Profile>,
    }

    if status == 400 && previous_refresh.is_none() {
        match decode::<Rejection>(bytes)?.error.as_str() {
            "authorization_pending" => return Ok(TokenResponse::Pending),
            "slow_down" => return Ok(TokenResponse::SlowDown),
            _ => {}
        }
    }
    if !(200..300).contains(&status) {
        return Err(oauth_error(status, bytes));
    }
    let token: Response = decode(bytes)?;
    if token.access_token.is_empty()
        || token.token_type.is_empty()
        || token.refresh_token.as_deref() == Some("")
    {
        return Err(Error::InvalidResponse);
    }
    Ok(TokenResponse::Authorized(Box::new(LoginResult {
        tokens: Tokens {
            access_token: token.access_token,
            refresh_token: token
                .refresh_token
                .or_else(|| previous_refresh.map(str::to_owned)),
            token_type: Some(token.token_type),
            expires_in: token.expires_in,
            scope: token.scope,
            client_token: None,
        },
        selected_profile: token.selected_profile,
        available_profiles: token.available_profiles,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> ThirdPartySource {
        serde_json::from_str(
            r#"{"id":"id","name":"OAuth","apiUrl":"https://example.test/base","authType":"oauth"}"#,
        )
        .unwrap()
    }

    #[test]
    fn options_override_source_fields_and_use_default_endpoints() {
        let mut source = source();
        assert!(matches!(
            OAuth::new(&source, OAuthOptions::default()),
            Err(Error::InvalidInput)
        ));
        source.preset.client_id = Some(" stored ".into());
        let oauth = OAuth::new(&source, OAuthOptions::default()).unwrap();
        assert_eq!(oauth.client_id, "stored");
        assert_eq!(oauth.scope, None);
        assert_eq!(oauth.device_endpoint.path(), "/base/device_authorization");
        assert_eq!(oauth.token_endpoint.path(), "/base/token");

        source.preset.scope = Some("openid profile".into());
        source.preset.device_code_path = Some("/oauth/device".into());
        source.preset.token_path = Some("oauth/token".into());
        let oauth = OAuth::new(&source, OAuthOptions::default()).unwrap();
        assert_eq!(oauth.scope.as_deref(), Some("openid profile"));
        assert_eq!(oauth.device_endpoint.path(), "/base/oauth/device");
        assert_eq!(oauth.token_endpoint.path(), "/base/oauth/token");

        let oauth = OAuth::new(
            &source,
            OAuthOptions {
                client_id: Some(" override ".into()),
                scope: Some("profile".into()),
                device_authorization_path: Some("device".into()),
                token_path: Some("token".into()),
            },
        )
        .unwrap();
        assert_eq!(oauth.client_id, "override");
        assert_eq!(oauth.scope.as_deref(), Some("profile"));
        assert_eq!(oauth.device_endpoint.path(), "/base/device");
        assert_eq!(oauth.token_endpoint.path(), "/base/token");
    }

    #[test]
    fn device_token_can_carry_a_minecraft_profile() {
        let TokenResponse::Authorized(result) = parse_token(
            200,
            br#"{"access_token":"oauth-token","token_type":"Bearer","selected_profile":{"id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","name":"OAuthPlayer"}}"#,
            None,
        ).unwrap() else {
            panic!("expected authorized device token");
        };
        assert!(matches!(
            super::super::session::login_profiles(*result),
            Ok(super::super::session::LoginProfiles::Selected(profile, _)) if profile.name == "OAuthPlayer"
        ));
    }

    #[test]
    fn poll_backoff_and_terminal_states() {
        let authorization = parse_device(br#"{"device_code":"device","user_code":"user","verification_uri":"https://example.test/activate","expires_in":900}"#).unwrap();
        let oauth = OAuth::new(
            &source(),
            OAuthOptions {
                client_id: Some("client".to_owned()),
                ..OAuthOptions::default()
            },
        )
        .unwrap();
        let started = Instant::now();
        let mut session = DeviceSession {
            authorization,
            oauth,
            started,
            last_attempt: started,
            interval: Duration::from_secs(5),
            finished: false,
        };

        assert!(
            matches!(session.apply_poll_result(Ok(TokenResponse::SlowDown)), Ok(Poll::SlowDown { retry_after }) if retry_after == Duration::from_secs(10))
        );
        assert!(
            matches!(session.apply_poll_result(Ok(TokenResponse::Pending)), Ok(Poll::Pending { retry_after }) if retry_after == Duration::from_secs(10))
        );
        assert!(matches!(
            session.apply_poll_result(Err(Error::Network)),
            Err(Error::Network)
        ));
        assert_eq!(session.interval, Duration::from_secs(20));
        assert!(matches!(
            session.apply_poll_result(Err(Error::AccessDenied)),
            Err(Error::AccessDenied)
        ));
        assert_eq!(session.check_active(), Err(Error::SessionFinished));

        session.finished = false;
        session.authorization.expires_in = 0;
        assert_eq!(session.check_active(), Err(Error::ExpiredToken));
        assert_eq!(session.check_active(), Err(Error::SessionFinished));
    }
}
