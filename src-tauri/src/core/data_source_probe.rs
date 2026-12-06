//! 数据源连通性探测。
//!
//! 设置页的「数据源」分区需要给每个地址一个「可用 / 失败 + 原因 + 耗时」的结论。
//! 这里统一使用项目的 `reqwest::blocking::Client` 发送 `HEAD` 请求，同时覆盖
//! `http://` 与 `https://`，只检查响应状态与往返耗时，不解析正文。

use std::{
    error::Error as StdError,
    io,
    time::{Duration, Instant},
};

/// 探测超时。设置页是点一下等一次，不宜超过 10 秒。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// 探测结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReport {
    /// 是否拿到了 2xx/3xx 状态。
    pub ok: bool,
    /// 给用户看的一句话结论。
    pub message: String,
    /// 往返耗时（毫秒）。
    pub ms: i64,
}

impl ProbeReport {
    fn failure(message: impl Into<String>, ms: i64) -> Self {
        Self {
            ok: false,
            message: message.into(),
            ms,
        }
    }
}

/// 解析后的地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    /// 路径 + 查询串，至少是 `/`。
    pub path: String,
}

/// 只接受 `http://` 与 `https://`。
pub fn parse_url(url: &str) -> Result<Target, String> {
    let text = url.trim();
    if text.is_empty() {
        return Err("地址为空。".into());
    }
    let (secure, rest) = if let Some(rest) = text.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = text.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err("只支持 http:// 与 https:// 地址。".into());
    };

    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err("地址缺少主机名。".into());
    }
    // 去掉 userinfo：数据源不需要它，出现通常说明地址贴错了。
    let authority = match authority.rsplit_once('@') {
        Some((_, host)) => host,
        None => authority,
    };

    let default_port = if secure { 443 } else { 80 };
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let (host, tail) = inner
            .split_once(']')
            .ok_or_else(|| "IPv6 地址缺少右方括号。".to_string())?;
        let port = match tail.strip_prefix(':') {
            None | Some("") => default_port,
            Some(value) => value
                .parse::<u16>()
                .map_err(|_| format!("端口 `{value}` 不合法。"))?,
        };
        if port == 0 {
            return Err("端口不能为 0。".into());
        }
        (host.to_string(), port)
    } else if let Some((host, port_text)) = authority.rsplit_once(':') {
        // `host:80:90` 这种多冒号的非 IPv6 地址无法判断哪个是端口，
        // 直接拒绝，与 `server_ping::split_address` 保持一致。
        if host.contains(':') {
            return Err("地址里有多个冒号，IPv6 需要用方括号括起来。".into());
        }
        let port = port_text
            .parse::<u16>()
            .map_err(|_| format!("端口 `{port_text}` 不合法。"))?;
        if port == 0 {
            return Err("端口不能为 0。".into());
        }
        (host.to_string(), port)
    } else {
        (authority.to_string(), default_port)
    };
    if host.is_empty() {
        return Err("地址缺少主机名。".into());
    }

    let path = if path.is_empty() {
        "/".to_string()
    } else {
        path.to_string()
    };
    // fragment 不参与请求。
    let path = match path.split_once('#') {
        Some((head, _)) => head.to_string(),
        None => path,
    };
    let path = if path.starts_with('?') {
        format!("/{path}")
    } else if path.is_empty() {
        "/".to_string()
    } else {
        path
    };
    Ok(Target {
        secure,
        host,
        port,
        path,
    })
}

/// 用默认超时探测一个 `http://` 或 `https://` 地址。
pub fn probe(url: &str) -> ProbeReport {
    probe_with(url, DEFAULT_TIMEOUT)
}

/// 统一探测 `http://` 与 `https://` 地址，`timeout` 作用于整个请求周期。
pub fn probe_with(url: &str, timeout: Duration) -> ProbeReport {
    probe_internal(url, timeout, false)
}

fn probe_internal(url: &str, timeout: Duration, disable_proxy: bool) -> ProbeReport {
    let trimmed = url.trim();
    if let Err(message) = parse_url(trimmed) {
        return ProbeReport::failure(message, 0);
    }

    let started = Instant::now();
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .user_agent(concat!("MCUGLauncher/", env!("CARGO_PKG_VERSION")));
    if disable_proxy {
        builder = builder.no_proxy();
    }
    let client = match builder.build() {
        Ok(client) => client,
        Err(error) => {
            return ProbeReport::failure(
                format!("无法创建网络客户端：{error}"),
                started.elapsed().as_millis() as i64,
            );
        }
    };

    match client.head(trimmed).send() {
        Ok(response) => {
            let status = response.status().as_u16();
            ProbeReport {
                ok: (200..400).contains(&status),
                message: describe_status(status),
                ms: started.elapsed().as_millis() as i64,
            }
        }
        Err(error) => ProbeReport::failure(
            describe_reqwest_error(error),
            started.elapsed().as_millis() as i64,
        ),
    }
}

fn describe_reqwest_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        return "连接超时。".into();
    }
    let mut current: Option<&(dyn StdError + 'static)> = Some(&error);
    while let Some(source) = current {
        if let Some(io_error) = source.downcast_ref::<io::Error>() {
            match io_error.kind() {
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
                    return "连接超时。".into();
                }
                io::ErrorKind::ConnectionRefused => return "服务器拒绝连接。".into(),
                io::ErrorKind::ConnectionReset => return "连接被重置。".into(),
                _ => {}
            }
        }
        current = source.source();
    }
    let is_connect = error.is_connect();
    let summary = error.without_url();
    if is_connect {
        return format!("连接失败：{summary}");
    }
    format!("探测失败：{summary}")
}

fn describe_status(status: u16) -> String {
    match status {
        200..=299 => format!("HTTP {status}"),
        300..=399 => format!("HTTP {status}（重定向）"),
        401 | 403 => format!("HTTP {status}（需要权限）"),
        404 => "HTTP 404（地址不存在）".into(),
        429 => "HTTP 429（请求过于频繁）".into(),
        500..=599 => format!("HTTP {status}（服务端错误）"),
        _ => format!("HTTP {status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn parses_https_urls() {
        let target = parse_url("https://example.com/path?a=1").unwrap();
        assert!(target.secure);
        assert_eq!(target.host, "example.com");
        assert_eq!(target.port, 443);
        assert_eq!(target.path, "/path?a=1");
    }

    #[test]
    fn parses_http_urls_with_ports() {
        let target = parse_url("http://127.0.0.1:8080/a/b").unwrap();
        assert!(!target.secure);
        assert_eq!(target.host, "127.0.0.1");
        assert_eq!(target.port, 8080);
        assert_eq!(target.path, "/a/b");
    }

    #[test]
    fn defaults_the_path_to_root() {
        assert_eq!(parse_url("https://example.com").unwrap().path, "/");
        assert_eq!(parse_url("https://example.com?x=1").unwrap().path, "/?x=1");
        assert_eq!(parse_url("http://host#frag").unwrap().path, "/");
    }

    #[test]
    fn strips_userinfo_and_fragment() {
        let target = parse_url("https://user:pass@example.com/x#frag").unwrap();
        assert_eq!(target.host, "example.com");
        assert_eq!(target.path, "/x");
    }

    #[test]
    fn parses_ipv6_literals() {
        let target = parse_url("http://[::1]:9000/p").unwrap();
        assert_eq!(target.host, "::1");
        assert_eq!(target.port, 9000);
        assert_eq!(target.path, "/p");
    }

    #[test]
    fn rejects_unsupported_schemes_and_garbage() {
        assert!(parse_url("ftp://example.com").is_err());
        assert!(parse_url("example.com/x").is_err());
        assert!(parse_url("").is_err());
        assert!(parse_url("https://").is_err());
        assert!(parse_url("http://host:70000").is_err());
        assert!(parse_url("http://[::1").is_err());
        assert!(parse_url("http://[::1]:0").is_err());
        assert!(parse_url("http://host:80:90").is_err());
        assert!(parse_url("http://host:0").is_err());
    }

    #[test]
    fn rejects_bad_urls_without_touching_the_network() {
        let report = probe("ftp://example.com");
        assert!(!report.ok);
        assert!(report.message.contains("http"));
        assert_eq!(report.ms, 0);
    }

    /// 起一个只回响应头的假 HTTP 服务，验证整条探测链路。
    fn spawn_fake_http(status_line: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut sink = [0u8; 512];
                let _ = stream.read(&mut sink);
                let _ = stream.write_all(status_line.as_bytes());
                let _ = stream.flush();
            }
        });
        format!("http://127.0.0.1:{port}/announcements.md")
    }

    #[test]
    fn probes_a_reachable_http_source() {
        let url = spawn_fake_http("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        let report = probe_internal(&url, DEFAULT_TIMEOUT, true);
        assert!(report.ok, "{}", report.message);
        assert!(report.message.contains("200"));
    }

    #[test]
    fn reports_a_missing_http_source() {
        let url = spawn_fake_http("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        let report = probe_internal(&url, DEFAULT_TIMEOUT, true);
        assert!(!report.ok);
        assert!(report.message.contains("404"));
    }

    #[test]
    fn reports_a_server_error() {
        let url = spawn_fake_http("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n");
        let report = probe_internal(&url, DEFAULT_TIMEOUT, true);
        assert!(!report.ok);
        assert!(report.message.contains("503"));
    }

    #[test]
    fn treats_a_refused_connection_as_a_failed_probe_for_http_and_https() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let http_report = probe_internal(
            &format!("http://127.0.0.1:{port}/x"),
            Duration::from_millis(500),
            true,
        );
        assert!(!http_report.ok);
        assert!(!http_report.message.is_empty());

        // HTTPS 与 HTTP 走同一条探测链路，不再返回"不支持 HTTPS"。
        let https_report = probe_internal(
            &format!("https://127.0.0.1:{port}/x"),
            Duration::from_millis(500),
            true,
        );
        assert!(!https_report.ok);
        assert!(!https_report.message.contains("由上层"));
        assert!(!https_report.message.is_empty());
    }

    #[test]
    fn treats_a_non_http_peer_as_a_failed_probe() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut sink = [0u8; 512];
                let _ = stream.read(&mut sink);
                let _ = stream.write_all(b"SSH-2.0-OpenSSH_9.0\r\n");
            }
        });
        let report = probe_internal(
            &format!("http://127.0.0.1:{port}/x"),
            Duration::from_millis(500),
            true,
        );
        assert!(!report.ok);
    }
}
