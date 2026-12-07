use std::time::Duration;

use reqwest::blocking::Client;
use serde::Deserialize;

use super::{Error, decode, send};

const CLIENT_ID: &str = "b2468fd2-7996-4f42-8857-5b65d834ef5c";
const SCOPE: &str = "XboxLive.signin offline_access";
const DEVICE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";

#[derive(Deserialize)]
pub(crate) struct DeviceCode {
    device_code: String,
    pub user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    pub expires_in: u64,
    interval: Option<u64>,
}

impl DeviceCode {
    pub fn url(&self) -> &str {
        self.verification_uri_complete
            .as_deref()
            .unwrap_or(&self.verification_uri)
    }

    pub fn interval(&self) -> Duration {
        Duration::from_secs(self.interval.unwrap_or(5).max(1))
    }
}

#[derive(Deserialize)]
pub(super) struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct OAuthError {
    error: String,
}

pub(super) enum Poll {
    Pending,
    SlowDown,
    Expired,
    Authorized(Tokens),
}

pub(crate) fn request_device_code(client: &Client) -> Result<DeviceCode, Error> {
    decode(
        send(
            client
                .post(DEVICE_URL)
                .form(&[("client_id", CLIENT_ID), ("scope", SCOPE)]),
        )?,
        "Microsoft 设备码",
    )
}

pub(super) fn poll(client: &Client, code: &DeviceCode) -> Result<Poll, Error> {
    let response = send(client.post(TOKEN_URL).form(&[
        ("client_id", CLIENT_ID),
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("device_code", &code.device_code),
    ]))?;
    if response.status().is_success() {
        return decode(response, "Microsoft OAuth").map(Poll::Authorized);
    }
    let status = response.status();
    let body: OAuthError = response
        .json()
        .map_err(|_| Error::http("Microsoft OAuth", status))?;
    classify_poll(&body.error)
}

fn classify_poll(code: &str) -> Result<Poll, Error> {
    match code {
        "authorization_pending" => Ok(Poll::Pending),
        "slow_down" => Ok(Poll::SlowDown),
        "expired_token" => Ok(Poll::Expired),
        "access_denied" | "authorization_declined" => Err(Error::auth("微软登录授权已被拒绝。")),
        _ => Err(Error::auth("微软设备授权失败，请重新登录。")),
    }
}

pub(super) fn refresh(client: &Client, token: &str) -> Result<Tokens, Error> {
    let response = send(client.post(TOKEN_URL).form(&[
        ("client_id", CLIENT_ID),
        ("scope", SCOPE),
        ("grant_type", "refresh_token"),
        ("refresh_token", token),
    ]))?;
    let status = response.status();
    if status.is_client_error() && status != reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(Error::auth("微软登录已失效，请重新登录。"));
    }
    decode(response, "Microsoft OAuth 刷新")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_response_prefers_complete_uri_and_uses_plain_uri_as_fallback() {
        let mut body = serde_json::json!({
            "device_code": "secret", "user_code": "ABCD", "expires_in": 60,
            "verification_uri": "https://microsoft.com/link"
        });
        let code: DeviceCode = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(code.url(), "https://microsoft.com/link");
        assert_eq!(code.interval(), Duration::from_secs(5));
        body["verification_uri_complete"] =
            serde_json::json!("https://microsoft.com/link?code=ABCD");
        let code: DeviceCode = serde_json::from_value(body).unwrap();
        assert_eq!(code.url(), "https://microsoft.com/link?code=ABCD");
    }

    #[test]
    fn oauth_poll_errors_are_classified() {
        assert!(matches!(
            classify_poll("authorization_pending"),
            Ok(Poll::Pending)
        ));
        assert!(matches!(classify_poll("slow_down"), Ok(Poll::SlowDown)));
        assert!(matches!(classify_poll("expired_token"), Ok(Poll::Expired)));
        assert!(matches!(
            classify_poll("access_denied"),
            Err(Error {
                code: "AUTH_REQUIRED",
                ..
            })
        ));
    }
}
