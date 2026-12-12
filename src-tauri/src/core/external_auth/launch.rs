use crate::core::{
    game_launch::PlayerProfile,
    microsoft::{
        Error,
        store::{AccountRecord, CredentialStore},
    },
};

use super::{Tokens, normalized_public_root, source_id};

pub(crate) fn api_url(account: &AccountRecord) -> Result<&str, Error> {
    let url = account
        .api_url
        .as_deref()
        .ok_or_else(|| Error::auth("外置账号缺少认证服务地址，请重新登录该外置账号。"))?;
    if normalized_public_root(url).as_deref() != Ok(url)
        || account.source_id.as_deref() != Some(source_id(url).as_str())
    {
        return Err(Error::auth(
            "外置账号的认证服务地址无效，请重新登录该外置账号。",
        ));
    }
    Ok(url)
}

pub(crate) fn resolve_profile(
    credentials: &CredentialStore,
    account: &AccountRecord,
) -> Result<PlayerProfile, Error> {
    credentials.with_account(&account.id, || {
        let secret = credentials.read_external(&account.id)?.ok_or_else(|| {
            Error::auth("系统凭据库中没有此账号的外置登录凭据，请重新登录该外置账号。")
        })?;
        profile_from_secret(account, &secret)
    })
}

fn profile_from_secret(account: &AccountRecord, secret: &[u8]) -> Result<PlayerProfile, Error> {
    let invalid = || Error::auth("外置账号凭据无效，请重新登录该外置账号。");
    let tokens: Tokens = serde_json::from_slice(secret).map_err(|_| invalid())?;
    if tokens.access_token.trim().is_empty() {
        return Err(invalid());
    }
    Ok(PlayerProfile {
        name: account.player.clone(),
        uuid: account.uuid.clone(),
        user_type: "mojang".into(),
        access_token: tokens.access_token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::microsoft::store::{AccountsWrite, load_accounts};

    const URL: &str = "https://example.com/yggdrasil";
    const UUID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn old_account_can_be_loaded_but_launch_requires_relogin() {
        let directory = tempfile::tempdir().unwrap();
        let account = AccountRecord::external(&source_id(URL), UUID, "Steve", None).unwrap();
        AccountsWrite::stage(directory.path(), &[account])
            .unwrap()
            .commit(directory.path())
            .unwrap();
        let records = load_accounts(directory.path()).unwrap();
        assert!(records[0].api_url.is_none());
        let error = api_url(&records[0]).unwrap_err();
        assert_eq!(error.code, "AUTH_REQUIRED");
        assert!(error.message.contains("请重新登录该外置账号"));
    }

    #[test]
    fn builds_mojang_profile_from_external_credentials() {
        let mut account =
            AccountRecord::external(&source_id(URL), UUID, "Steve", Some(URL)).unwrap();
        assert_eq!(api_url(&account).unwrap(), URL);
        let player = profile_from_secret(
            &account,
            br#"{"accessToken":"access","clientToken":"client"}"#,
        )
        .unwrap();
        assert_eq!(player.name, "Steve");
        assert_eq!(player.uuid, UUID);
        assert_eq!(player.user_type, "mojang");
        assert_eq!(player.access_token, "access");
        for invalid in [b"{}".as_slice(), br#"{"accessToken":""}"#] {
            assert!(profile_from_secret(&account, invalid).is_err());
        }
        account.api_url = Some("https://example.org/different".into());
        assert!(api_url(&account).is_err());
    }
}
