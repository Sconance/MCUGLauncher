use std::fs;

use tempfile::TempDir;

use super::{
    AuthType, Error, SourcePresetInput, ThirdPartySource, check_status,
    commands::*,
    endpoint,
    oauth::{TokenResponse, parse_device, parse_token},
    yggdrasil::{parse_login, parse_validation},
};

#[test]
fn oauth_preset_round_trips_and_can_be_replaced_or_cleared() {
    let directory = TempDir::new().unwrap();
    let config = directory.path();
    let source = add_third_party_source(
        config,
        "OAuth",
        "https://example.test/base",
        AuthType::OAuth,
        Some(SourcePresetInput {
            client_id: Some(" client ".into()),
            scope: Some("openid profile".into()),
            device_code_path: Some("/oauth/device".into()),
            token_path: Some("oauth/token".into()),
        }),
    )
    .unwrap();
    assert_eq!(source.preset.client_id.as_deref(), Some("client"));
    assert_eq!(
        list_third_party_sources(config).unwrap(),
        std::slice::from_ref(&source)
    );
    let path = config.join("login-sources.json");
    let file: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(file["sources"][0]["deviceCodePath"], "/oauth/device");

    let renamed =
        update_third_party_source(config, &source.id, Some("Renamed"), None, None).unwrap();
    assert_eq!(renamed.preset, source.preset);
    for preset in [
        SourcePresetInput {
            client_id: Some("new-client".into()),
            ..Default::default()
        },
        SourcePresetInput::default(),
    ] {
        let updated =
            update_third_party_source(config, &source.id, None, None, Some(preset.clone()))
                .unwrap();
        assert_eq!(updated.id, source.id);
        assert_eq!(updated.preset, preset);
        assert_eq!(list_third_party_sources(config).unwrap(), [updated]);
    }
    let file: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(file["sources"][0].as_object().unwrap().len(), 4);
}

#[test]
fn legacy_sources_load_and_invalid_presets_are_rejected() {
    let directory = TempDir::new().unwrap();
    let config = directory.path();
    let path = config.join("login-sources.json");
    let mut file = serde_json::json!({
        "schemaVersion": 1,
        "sources": [{"id": "id", "name": "OAuth", "apiUrl": "https://example.test", "authType": "oauth"}]
    });
    let legacy = file.to_string();
    fs::write(&path, &legacy).unwrap();
    let sources = list_third_party_sources(config).unwrap();
    assert_eq!(sources[0].preset, SourcePresetInput::default());

    for (field, value) in [
        ("clientId", "  "),
        ("deviceCodePath", "../device"),
        ("deviceCodePath", "//other.test/device"),
        ("tokenPath", "https://other.test/token"),
        ("tokenPath", "token?param=1"),
        ("tokenPath", "oauth/%2e%2e/token"),
    ] {
        file["sources"][0][field] = value.into();
        let preset =
            serde_json::from_value::<SourcePresetInput>(file["sources"][0].clone()).unwrap();
        assert_eq!(
            add_third_party_source(
                config,
                "OAuth",
                "https://example.test",
                AuthType::OAuth,
                Some(preset.clone())
            ),
            Err(Error::InvalidInput),
        );
        assert_eq!(
            update_third_party_source(config, "id", None, None, Some(preset)),
            Err(Error::InvalidInput),
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), legacy);
        fs::write(&path, file.to_string()).unwrap();
        assert_eq!(list_third_party_sources(config), Err(Error::InvalidStore));
        file["sources"][0].as_object_mut().unwrap().remove(field);
        fs::write(&path, &legacy).unwrap();
    }
}

#[test]
fn source_crud_reloads_from_disk() {
    let directory = TempDir::new().unwrap();
    let config = directory.path().join("config");
    assert!(list_third_party_sources(&config).unwrap().is_empty());
    assert!(!config.exists());

    let first = add_third_party_source(
        &config,
        " Example ",
        " HTTPS://EXAMPLE.test:443/base/// ",
        AuthType::Yggdrasil,
        None,
    )
    .unwrap();
    let second = add_third_party_source(
        &config,
        "OAuth",
        "http://example.test/",
        AuthType::OAuth,
        None,
    )
    .unwrap();
    assert_eq!(first.name, "Example");
    assert_eq!(first.api_url, "https://example.test/base");
    assert_ne!(first.id, second.id);
    assert_eq!(
        list_third_party_sources(&config).unwrap(),
        [first.clone(), second.clone()]
    );

    let updated = update_third_party_source(
        &config,
        &first.id,
        Some("Renamed"),
        Some("https://auth.example.test/"),
        None,
    )
    .unwrap();
    assert_eq!(updated.id, first.id);
    assert_eq!(updated.auth_type, AuthType::Yggdrasil);
    assert_eq!(updated.name, "Renamed");
    assert_eq!(updated.api_url, "https://auth.example.test");
    remove_third_party_source(&config, &first.id).unwrap();
    assert_eq!(
        remove_third_party_source(&config, &first.id),
        Err(Error::SourceNotFound)
    );
    assert_eq!(list_third_party_sources(&config).unwrap(), [second]);
    let file: serde_json::Value =
        serde_json::from_slice(&fs::read(config.join("login-sources.json")).unwrap()).unwrap();
    assert_eq!(file["schemaVersion"], 1);
    assert_eq!(file["sources"][0]["authType"], "oauth");
    assert_eq!(fs::read_dir(&config).unwrap().count(), 1);
}

#[test]
fn invalid_sources_preserve_existing_file() {
    let directory = TempDir::new().unwrap();
    let config = directory.path();
    let saved = add_third_party_source(
        config,
        "Saved",
        "https://example.test",
        AuthType::Yggdrasil,
        None,
    )
    .unwrap();
    let path = config.join("login-sources.json");
    let before = fs::read(&path).unwrap();
    for url in [
        "example.test",
        "ftp://example.test",
        "https://user:pass@example.test",
        "https://example.test/?q=1",
        "https://example.test/#fragment",
    ] {
        assert_eq!(
            add_third_party_source(config, "Name", url, AuthType::Yggdrasil, None),
            Err(Error::InvalidInput),
            "{url}"
        );
    }
    assert_eq!(
        update_third_party_source(config, &saved.id, Some(" "), None, None),
        Err(Error::InvalidInput)
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    let invalid_type =
        r#"{"id":"id","name":"Name","apiUrl":"https://example.test","authType":"saml"}"#;
    assert!(serde_json::from_str::<ThirdPartySource>(invalid_type).is_err());
    let invalid_file = format!(r#"{{"schemaVersion":1,"sources":[{invalid_type}]}}"#);
    fs::write(&path, &invalid_file).unwrap();
    assert_eq!(list_third_party_sources(config), Err(Error::InvalidStore));
    assert_eq!(
        add_third_party_source(
            config,
            "Name",
            "https://example.test",
            AuthType::OAuth,
            None
        ),
        Err(Error::InvalidStore)
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), invalid_file);

    fs::write(&path, r#"{"schemaVersion":2,"sources":[]}"#).unwrap();
    assert_eq!(list_third_party_sources(config), Err(Error::InvalidStore));
}

#[test]
fn concurrent_source_updates_are_serialized() {
    let directory = TempDir::new().unwrap();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                add_third_party_source(
                    directory.path(),
                    "Example",
                    "https://example.test",
                    AuthType::Yggdrasil,
                    None,
                )
                .unwrap()
            });
        }
    });
    assert_eq!(list_third_party_sources(directory.path()).unwrap().len(), 8);
}

#[test]
fn yggdrasil_login_parses_selected_candidate_and_empty_profiles() {
    let selected = parse_login(br#"{"accessToken":"access","clientToken":"client","selectedProfile":{"id":"one","name":"First"}}"#, "client").unwrap();
    assert_eq!(selected.tokens.access_token, "access");
    assert_eq!(selected.selected_profile.unwrap().name, "First");

    let candidates = parse_login(br#"{"accessToken":"access","clientToken":"client","availableProfiles":[{"id":"one","name":"First"},{"id":"two","name":"Second"}]}"#, "client").unwrap();
    assert!(candidates.selected_profile.is_none());
    assert_eq!(candidates.available_profiles.len(), 2);
    assert_eq!(candidates.available_profiles[1].id, "two");

    let empty = parse_login(
        br#"{"accessToken":"access","clientToken":"client","availableProfiles":null}"#,
        "client",
    )
    .unwrap();
    assert!(empty.selected_profile.is_none());
    assert!(empty.available_profiles.is_empty());
    assert!(matches!(
        parse_login(
            br#"{"accessToken":"access","clientToken":"mismatch"}"#,
            "client"
        ),
        Err(Error::InvalidResponse)
    ));
    assert!(matches!(
        parse_login(b"{}", "client"),
        Err(Error::InvalidResponse)
    ));
}

#[test]
fn yggdrasil_status_mapping() {
    assert_eq!(check_status(403), Err(Error::InvalidCredentials));
    assert_eq!(check_status(429), Err(Error::RateLimited));
    assert_eq!(check_status(503), Err(Error::ServiceUnavailable));
    assert_eq!(parse_validation(204), Ok(true));
    assert_eq!(parse_validation(403), Ok(false));
    assert_eq!(parse_validation(200), Err(Error::InvalidResponse));
}

#[test]
fn oauth_device_and_endpoint_parsing() {
    let device = parse_device(br#"{"device_code":"device","user_code":"user","verification_uri":"https://example.test/activate","expires_in":900}"#).unwrap();
    assert_eq!(device.user_code, "user");
    assert_eq!(device.verification_uri, "https://example.test/activate");
    assert_eq!(device.interval, 5);
    assert_eq!(device.expires_in, 900);
    assert!(matches!(parse_device(br#"{"device_code":"device","user_code":"user","verification_uri":"ftp://example.test","expires_in":900}"#), Err(Error::InvalidResponse)));
    assert_eq!(
        endpoint("https://example.test/oauth", "/v2/token")
            .unwrap()
            .as_str(),
        "https://example.test/oauth/v2/token"
    );
    for path in [
        "../token",
        "//other.test/token",
        "https://other.test/token",
        "%2e%2e/token",
        "token?x=y",
    ] {
        assert_eq!(
            endpoint("https://example.test/oauth", path),
            Err(Error::InvalidInput)
        );
    }
}

#[test]
fn oauth_poll_statuses_and_token_refresh() {
    assert!(matches!(
        parse_token(400, br#"{"error":"authorization_pending"}"#, None),
        Ok(TokenResponse::Pending)
    ));
    assert!(matches!(
        parse_token(400, br#"{"error":"slow_down"}"#, None),
        Ok(TokenResponse::SlowDown)
    ));
    assert!(matches!(
        parse_token(403, br#"{"error":"access_denied"}"#, None),
        Err(Error::AccessDenied)
    ));
    assert!(matches!(
        parse_token(400, br#"{"error":"expired_token"}"#, None),
        Err(Error::ExpiredToken)
    ));
    assert!(matches!(
        parse_token(429, b"", None),
        Err(Error::RateLimited)
    ));
    assert!(matches!(
        parse_token(503, b"", None),
        Err(Error::ServiceUnavailable)
    ));

    let response =
        br#"{"access_token":"new","token_type":"Bearer","expires_in":3600,"scope":"account"}"#;
    let TokenResponse::Authorized(login) = parse_token(200, response, None).unwrap() else {
        panic!("expected token")
    };
    assert_eq!(login.tokens.access_token, "new");
    assert_eq!(login.tokens.expires_in, Some(3600));
    assert!(login.selected_profile.is_none());
    assert!(login.available_profiles.is_empty());

    let TokenResponse::Authorized(refreshed) = parse_token(200, response, Some("old")).unwrap()
    else {
        panic!("expected token")
    };
    assert_eq!(refreshed.tokens.refresh_token.as_deref(), Some("old"));
    let rotated = br#"{"access_token":"new","token_type":"Bearer","refresh_token":"rotated"}"#;
    let TokenResponse::Authorized(refreshed) = parse_token(200, rotated, Some("old")).unwrap()
    else {
        panic!("expected token")
    };
    assert_eq!(refreshed.tokens.refresh_token.as_deref(), Some("rotated"));
}
