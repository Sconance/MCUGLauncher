use reqwest::{Client, RequestBuilder};
use serde_json::json;

use super::{
    Deserialize, Error, LoginResult, Profile, Tokens, body, check_status, client, decode, endpoint,
    send,
};

pub(crate) struct Yggdrasil {
    client: Client,
    root: String,
}

impl Yggdrasil {
    pub fn new(root: &str) -> Result<Self, Error> {
        Ok(Self {
            client: client()?,
            root: super::normalize_root(root)?,
        })
    }

    pub fn with_client(root: String, client: Client) -> Self {
        Self { root, client }
    }

    pub async fn authenticate(
        &self,
        username: &str,
        password: &str,
        client_token: &str,
    ) -> Result<LoginResult, Error> {
        if username.trim().is_empty() || password.is_empty() || client_token.is_empty() {
            return Err(Error::InvalidInput);
        }
        let request = self
            .client
            .post(endpoint(&self.root, "authserver/authenticate")?)
            .json(&json!({
                "username": username,
                "password": password,
                "clientToken": client_token,
                "agent": {"name": "Minecraft", "version": 1},
                "requestUser": true
            }));
        read_login(request, client_token).await
    }

    pub async fn refresh(
        &self,
        access_token: &str,
        client_token: &str,
        selected: Option<&Profile>,
    ) -> Result<LoginResult, Error> {
        let mut payload = json!({
            "accessToken": access_token,
            "clientToken": client_token,
            "requestUser": true
        });
        if let Some(profile) = selected {
            payload["selectedProfile"] = json!({"id": profile.id, "name": profile.name});
        }
        let request = self
            .client
            .post(endpoint(&self.root, "authserver/refresh")?)
            .json(&payload);
        read_login(request, client_token).await
    }

    pub async fn validate(&self, access_token: &str, client_token: &str) -> Result<bool, Error> {
        let response = send(
            self.client
                .post(endpoint(&self.root, "authserver/validate")?)
                .json(&json!({
                    "accessToken": access_token,
                    "clientToken": client_token
                })),
        )
        .await?;
        parse_validation(response.status().as_u16())
    }

    pub async fn profiles(&self) -> Result<Vec<Profile>, Error> {
        self.read_profiles(
            self.client
                .get(endpoint(&self.root, "api/profiles/minecraft")?),
        )
        .await
    }

    pub async fn profiles_by_name(&self, names: &[String]) -> Result<Vec<Profile>, Error> {
        self.read_profiles(
            self.client
                .post(endpoint(&self.root, "api/profiles/minecraft")?)
                .json(names),
        )
        .await
    }

    async fn read_profiles(&self, request: RequestBuilder) -> Result<Vec<Profile>, Error> {
        let response = send(request).await?;
        check_status(response.status().as_u16())?;
        decode(&body(response).await?)
    }

    pub async fn signed_profile(&self, uuid: &str) -> Result<Option<Profile>, Error> {
        let id = uuid::Uuid::parse_str(uuid)
            .map_err(|_| Error::InvalidInput)?
            .simple();
        let mut url = endpoint(
            &self.root,
            &format!("sessionserver/session/minecraft/profile/{id}"),
        )?;
        url.query_pairs_mut().append_pair("unsigned", "false");
        let response = send(self.client.get(url)).await?;
        let status = response.status().as_u16();
        if status == 204 {
            return Ok(None);
        }
        check_status(status)?;
        decode(&body(response).await?).map(Some)
    }
}

pub(super) fn parse_validation(status: u16) -> Result<bool, Error> {
    match status {
        204 => Ok(true),
        403 => Ok(false),
        _ => check_status(status).and(Err(Error::InvalidResponse)),
    }
}

async fn read_login(request: RequestBuilder, client_token: &str) -> Result<LoginResult, Error> {
    let response = send(request).await?;
    check_status(response.status().as_u16())?;
    parse_login(&body(response).await?, client_token)
}

pub(super) fn parse_login(body: &[u8], client_token: &str) -> Result<LoginResult, Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Response {
        access_token: String,
        client_token: String,
        selected_profile: Option<Profile>,
        available_profiles: Option<Vec<Profile>>,
    }

    let response: Response = decode(body)?;
    if response.access_token.is_empty()
        || response.client_token.is_empty()
        || response.client_token != client_token
    {
        return Err(Error::InvalidResponse);
    }
    Ok(LoginResult {
        tokens: Tokens {
            access_token: response.access_token,
            client_token: Some(response.client_token),
            refresh_token: None,
            token_type: None,
            expires_in: None,
            scope: None,
        },
        selected_profile: response.selected_profile,
        available_profiles: response.available_profiles.unwrap_or_default(),
    })
}
