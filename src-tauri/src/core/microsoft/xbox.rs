use reqwest::{StatusCode, blocking::Client};
use serde::Deserialize;
use serde_json::json;

use super::{Error, decode, send, store::MinecraftToken};

const MINECRAFT: &str = "https://api.minecraftservices.com";

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxToken {
    token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XstsToken {
    token: String,
    display_claims: Claims,
}

#[derive(Deserialize)]
struct Claims {
    xui: Vec<UserHash>,
}

#[derive(Deserialize)]
struct UserHash {
    uhs: String,
}

#[derive(Deserialize)]
struct XstsFailure {
    #[serde(rename = "XErr")]
    code: u64,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct Entitlements {
    items: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
pub(super) struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    capes: Vec<Cape>,
}

#[derive(Deserialize)]
struct Cape {
    state: String,
    url: String,
}

impl Profile {
    pub(super) fn active_cape(self) -> Option<String> {
        self.capes.into_iter().find_map(|cape| {
            (cape.state == "ACTIVE"
                && reqwest::Url::parse(&cape.url)
                    .is_ok_and(|url| matches!(url.scheme(), "http" | "https")))
            .then_some(cape.url)
        })
    }
}

fn xsts_error(code: u64) -> Error {
    Error::auth(match code {
        2148916227 => "该 Xbox 账号已被封禁。",
        2148916223 | 2148916233 => "该微软账号尚未创建 Xbox 档案，请先登录 Xbox 创建档案。",
        2148916234 => "尚未接受 Xbox 服务条款，请登录 Xbox 并接受条款。",
        2148916235 => "Xbox 服务在该账号所在地区不可用。",
        2148916229 | 2148916236..=2148916239 => {
            "该 Xbox 账号受年龄或家庭设置限制，请由家庭组织者授权。"
        }
        _ => return Error::auth(format!("Xbox 安全认证失败（XErr {code}）。")),
    })
}

fn identity_token(xsts: XstsToken) -> Result<String, Error> {
    let user = xsts
        .display_claims
        .xui
        .first()
        .filter(|user| !user.uhs.is_empty())
        .ok_or_else(|| Error::invalid_response("Xbox 安全认证"))?;
    if xsts.token.is_empty() {
        return Err(Error::invalid_response("Xbox 安全认证"));
    }
    Ok(format!("XBL3.0 x={};{}", user.uhs, xsts.token))
}

pub(super) fn exchange(
    client: &Client,
    microsoft: &str,
    check_active: &impl Fn() -> Result<(), Error>,
) -> Result<MinecraftToken, Error> {
    check_active()?;
    let ticket = format!("d={}", microsoft.strip_prefix("d=").unwrap_or(microsoft));
    let xbl: XboxToken = decode(send(client.post("https://user.auth.xboxlive.com/user/authenticate").json(&json!({
        "Properties": {"AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": ticket},
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    })))?, "Xbox Live")?;

    check_active()?;
    let response = send(
        client
            .post("https://xsts.auth.xboxlive.com/xsts/authorize")
            .json(&json!({
                "Properties": {"SandboxId": "RETAIL", "UserTokens": [xbl.token]},
                "RelyingParty": "rp://api.minecraftservices.com/",
                "TokenType": "JWT"
            })),
    )?;
    let status = response.status();
    if !status.is_success() {
        return Err(response.json::<XstsFailure>().map_or_else(
            |_| Error::http("Xbox 安全认证", status),
            |failure| xsts_error(failure.code),
        ));
    }
    let identity = identity_token(decode(response, "Xbox 安全认证")?)?;

    check_active()?;
    let response: TokenResponse = decode(
        send(
            client
                .post(format!("{MINECRAFT}/authentication/login_with_xbox"))
                .json(&json!({"identityToken": identity})),
        )?,
        "Minecraft 令牌",
    )?;
    let token = MinecraftToken::new(response.access_token, response.expires_in)?;

    check_active()?;
    let entitlements: Entitlements = decode(
        send(
            client
                .get(format!("{MINECRAFT}/entitlements/mcstore"))
                .bearer_auth(&token.access_token),
        )?,
        "Minecraft 权益",
    )?;
    if entitlements.items.is_empty() {
        return Err(Error::auth(
            "未检测到 Minecraft 游戏权益，可能尚未购买或 Game Pass 已到期。",
        ));
    }
    Ok(token)
}

pub(super) fn profile(client: &Client, access_token: &str) -> Result<Profile, Error> {
    let response = send(
        client
            .get(format!("{MINECRAFT}/minecraft/profile"))
            .bearer_auth(access_token),
    )?;
    if response.status() == StatusCode::NOT_FOUND {
        return Err(Error::auth(
            "尚未创建 Minecraft Java 版角色，请先创建角色后重试。",
        ));
    }
    decode(response, "Minecraft 角色")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xbl_xsts_and_minecraft_responses() {
        let xbl: XboxToken = serde_json::from_value(json!({"Token": "xbl"})).unwrap();
        assert_eq!(xbl.token, "xbl");
        let xsts: XstsToken = serde_json::from_value(json!({
            "Token": "xsts", "DisplayClaims": {"xui": [{"uhs": "hash"}]}
        }))
        .unwrap();
        assert_eq!(identity_token(xsts).unwrap(), "XBL3.0 x=hash;xsts");
        let missing =
            serde_json::from_value(json!({"Token": "xsts", "DisplayClaims": {"xui": []}})).unwrap();
        assert!(identity_token(missing).is_err());
        let token: TokenResponse =
            serde_json::from_value(json!({"access_token": "mc", "expires_in": 25})).unwrap();
        assert_eq!(token.expires_in, 25);
        assert_eq!(token.access_token, "mc");
        let profile: Profile =
            serde_json::from_value(json!({"id": "uuid", "name": "Player"})).unwrap();
        assert_eq!(profile.name, "Player");
        assert_eq!(profile.active_cape(), None);
        let entitlements: Entitlements = serde_json::from_value(json!({"items": []})).unwrap();
        assert!(entitlements.items.is_empty());
    }

    #[test]
    fn selects_only_an_active_http_cape_from_the_profile() {
        let profile: Profile = serde_json::from_value(json!({
            "id": "uuid",
            "name": "Player",
            "capes": [
                {"state": "INACTIVE", "url": "https://textures.minecraft.net/old"},
                {"state": "ACTIVE", "url": "file:///cape"},
                {"state": "ACTIVE", "url": "https://textures.minecraft.net/cape"}
            ]
        }))
        .unwrap();
        assert_eq!(
            profile.active_cape().as_deref(),
            Some("https://textures.minecraft.net/cape")
        );
    }

    #[test]
    fn classifies_xsts_errors() {
        for (code, message) in [
            (2148916227_u64, "封禁"),
            (2148916223, "创建"),
            (2148916233, "创建"),
            (2148916234, "条款"),
            (2148916235, "地区"),
            (2148916238, "家庭"),
        ] {
            let parsed: XstsFailure = serde_json::from_value(json!({"XErr": code})).unwrap();
            assert!(xsts_error(parsed.code).message.contains(message));
        }
    }
}
