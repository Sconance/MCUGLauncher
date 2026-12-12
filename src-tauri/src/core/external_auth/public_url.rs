use std::net::IpAddr;

use reqwest::{Client, Url};
use std::time::Duration;

use super::{Error, http_url, normalize_root};

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127 | 224..=255, _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 168, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
            )
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            // Global unicast, excluding special-use, documentation and transition prefixes.
            (0x2000..=0x3fff).contains(&a)
                && !matches!((a, b), (0x2001, 0..=0x1ff | 0xdb8) | (0x2002 | 0x3fff, _))
        }
    }
}

fn public_url(value: &str) -> Result<Url, Error> {
    let url = http_url(value)?;
    if url.scheme() != "https" {
        return Err(Error::InvalidInput);
    }
    match url.host() {
        Some(url_host) => {
            let host = url_host.to_string();
            let host = host.trim_end_matches('.');
            if let Ok(ip) = host.trim_matches(['[', ']']).parse() {
                return public_ip(ip).then_some(url).ok_or(Error::InvalidInput);
            }
            if !host.contains('.')
                || [
                    "localhost",
                    "local",
                    "internal",
                    "lan",
                    "home",
                    "arpa",
                    "test",
                    "invalid",
                    "onion",
                ]
                .iter()
                .any(|suffix| host.ends_with(&format!(".{suffix}")))
            {
                return Err(Error::InvalidInput);
            }
        }
        None => return Err(Error::InvalidInput),
    }
    Ok(url)
}

pub(crate) fn normalized_public_root(value: &str) -> Result<String, Error> {
    let mut url = public_url(value)?;
    if let Some(domain) = url.domain().filter(|domain| domain.ends_with('.')) {
        let domain = domain.trim_end_matches('.').to_owned();
        url.set_host(Some(&domain))
            .map_err(|_| Error::InvalidInput)?;
    }
    normalize_root(url.as_str())
}

async fn resolve_public(url: &Url) -> Result<Vec<std::net::SocketAddr>, Error> {
    let host = url
        .host_str()
        .ok_or(Error::InvalidInput)?
        .trim_matches(['[', ']']);
    let port = url.port_or_known_default().ok_or(Error::InvalidInput)?;
    let addresses: Vec<_> = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| Error::Network)?
    .map_err(|_| Error::Network)?
    .collect();
    checked_addresses(addresses)
}

fn checked_addresses(
    addresses: Vec<std::net::SocketAddr>,
) -> Result<Vec<std::net::SocketAddr>, Error> {
    if addresses.is_empty() || addresses.iter().any(|address| !public_ip(address.ip())) {
        return Err(Error::InvalidInput);
    }
    Ok(addresses)
}

pub(crate) async fn public_client(root: &str) -> Result<Client, Error> {
    let url = public_url(root)?;
    let addresses = resolve_public(&url).await?;
    let mut builder = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none());
    if let Some(domain) = url.domain() {
        builder = builder.resolve_to_addrs(domain, &addresses);
    }
    builder.build().map_err(|_| Error::Network)
}

pub(crate) async fn validate_authorization_url(value: &str) -> Result<String, Error> {
    let url = public_url(value)?;
    resolve_public(&url).await?;
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_local_and_reserved_targets() {
        for value in [
            "http://example.com",
            "https://localhost",
            "https://a.local.",
            "https://a.internal",
            "https://127.1",
            "https://0x7f000001",
            "https://10.1.2.3",
            "https://192.168.0.1",
            "https://172.31.255.255",
            "https://169.254.169.254",
            "https://100.64.0.1",
            "https://0.0.0.0",
            "https://224.0.0.1",
            "https://[::1]",
            "https://[fc00::1]",
            "https://[fe80::1]",
            "https://[::ffff:127.0.0.1]",
            "https://[2002:7f00:1::]",
            "https://user:pass@example.com",
        ] {
            assert_eq!(
                normalized_public_root(value),
                Err(Error::InvalidInput),
                "{value}"
            );
        }
        assert_eq!(
            normalized_public_root("https://Example.COM.:443/api///").unwrap(),
            "https://example.com/api"
        );
        let public = "8.8.8.8:443".parse().unwrap();
        let private = "127.0.0.1:443".parse().unwrap();
        assert!(checked_addresses(vec![public]).is_ok());
        assert!(checked_addresses(vec![public, private]).is_err());
    }
}
