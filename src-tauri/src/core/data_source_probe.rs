//! 数据源连通性探测。
//!
//! 设置页的「数据源」分区需要给每个地址一个「可用 / 失败 + 原因 + 耗时」的结论。
//! 这里只做「取一次响应头」，不解析正文——数据源格式（Markdown / JSON）由
//! 各自的读取路径负责，探测只回答"这个 URL 现在能不能拿到"。
//!
//! 只依赖标准库：目标是 TLS 之外的 HTTP 语义足够，而引入完整 HTTP 客户端
//! 会把「探测」这件小事变成一个新依赖面。HTTPS 地址交给 `TcpStream` 之外的
//! 上层（见 `probe_with`），本模块只负责解析 URL、拼请求、读状态行。

use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

/// 探测超时。设置页是点一下等一次，不宜超过 10 秒。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// 只读响应头的字节上限，避免对端一直发正文把内存吃掉。
const MAX_HEADER_BYTES: usize = 16 * 1024;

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
    // `http://host?x=1` 会得到 `?x=1`，直接拼进请求行会变成
    // `HEAD ?x=1 HTTP/1.1`——非法请求行，服务器回 400，合法 URL 被判失败。
    // 路径为空时补一个 `/`。
    let path = if path.starts_with("?") {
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

/// 用默认超时探测一个地址。
pub fn probe(url: &str) -> ProbeReport {
    probe_with(url, DEFAULT_TIMEOUT)
}

/// 探测一个地址，`timeout` 同时作用于连接、写入与读取。
///
/// 只处理 `http://`：`https` 需要 TLS，由调用方用自己的 HTTP 客户端处理
/// （见 `commands::implementation::test_data_source`，那里对 https 走 `reqwest`）。
/// 这里对 `https` 返回明确的失败结论，而不是假装成功。
pub fn probe_with(url: &str, timeout: Duration) -> ProbeReport {
    let started = Instant::now();
    let target = match parse_url(url) {
        Ok(target) => target,
        Err(message) => return ProbeReport::failure(message, 0),
    };
    if target.secure {
        return ProbeReport::failure(
            "该地址需要 HTTPS，请由上层 HTTP 客户端探测。",
            started.elapsed().as_millis() as i64,
        );
    }
    probe_plain(&target, timeout, started)
}

/// 把 `https` 地址的探测结果归一成同一个结论类型。
///
/// 调用方传入的是已经拿到的「状态码 / 错误」，本函数只负责措辞与耗时。
pub fn report_https(status: Option<u16>, error: Option<&str>, started: Instant) -> ProbeReport {
    let ms = started.elapsed().as_millis() as i64;
    match status {
        Some(status) => ProbeReport {
            ok: (200..400).contains(&status),
            message: describe_status(status),
            ms,
        },
        None => ProbeReport::failure(
            error.map_or_else(|| "HTTPS 探测失败。".to_string(), str::to_string),
            ms,
        ),
    }
}

/// 探测 `http://` 地址：建立连接、发 `HEAD`、读状态行。
pub fn probe_plain(target: &Target, timeout: Duration, started: Instant) -> ProbeReport {
    // 总预算：一个地址最多用掉剩余时间。双栈主机名会解析出多个地址，
    // 如果每个都单独给满额超时，最坏情况会翻倍。
    let deadline = started + timeout;

    let addresses = match (target.host.as_str(), target.port).to_socket_addrs() {
        Ok(addresses) => addresses.collect::<Vec<_>>(),
        Err(error) => {
            return ProbeReport::failure(
                format!("无法解析主机名：{error}"),
                started.elapsed().as_millis() as i64,
            );
        }
    };
    if addresses.is_empty() {
        return ProbeReport::failure(
            "主机名没有解析到任何地址。",
            started.elapsed().as_millis() as i64,
        );
    }

    let mut last = String::from("连接失败。");
    for address in addresses {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            last = "连接超时。".into();
            break;
        }
        match TcpStream::connect_timeout(&address, remaining) {
            Ok(mut stream) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let read_timeout = if remaining.is_zero() {
                    timeout
                } else {
                    remaining
                };
                let _ = stream.set_read_timeout(Some(read_timeout));
                let _ = stream.set_write_timeout(Some(read_timeout));
                match request_head(&mut stream, target) {
                    Ok(status) => {
                        let ms = started.elapsed().as_millis() as i64;
                        let ok = (200..400).contains(&status);
                        return ProbeReport {
                            ok,
                            message: describe_status(status),
                            ms,
                        };
                    }
                    Err(error) => last = describe_io(&error),
                }
            }
            Err(error) => last = describe_io(&error),
        }
    }
    ProbeReport::failure(last, started.elapsed().as_millis() as i64)
}

fn describe_io(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "连接超时。".into(),
        io::ErrorKind::ConnectionRefused => "服务器拒绝连接。".into(),
        io::ErrorKind::ConnectionReset => "连接被重置。".into(),
        io::ErrorKind::NotFound => "无法解析主机名。".into(),
        _ => format!("连接失败：{error}"),
    }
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

/// 发一个 `HEAD` 请求并解析状态码。用 `HEAD` 是为了不下载正文。
fn request_head(stream: &mut TcpStream, target: &Target) -> io::Result<u16> {
    let request = format!(
        "HEAD {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: MCUGLauncher/{}\r\nAccept: */*\r\nConnection: close\r\n\r\n",
        target.path,
        host_header(target),
        env!("CARGO_PKG_VERSION"),
    );
    stream.write_all(request.as_bytes())?;
    stream.flush()?;

    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 512];
    loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") || buffer.len() >= MAX_HEADER_BYTES
        {
            break;
        }
    }
    parse_status_line(&buffer)
}

/// `Host` 头：IPv6 字面量要带方括号，非默认端口要带端口。
fn host_header(target: &Target) -> String {
    let default_port = if target.secure { 443 } else { 80 };
    let host = if target.host.contains(':') {
        format!("[{}]", target.host)
    } else {
        target.host.clone()
    };
    if target.port == default_port {
        host
    } else {
        format!("{host}:{}", target.port)
    }
}

fn parse_status_line(buffer: &[u8]) -> io::Result<u16> {
    let text = String::from_utf8_lossy(buffer);
    let line = text.lines().next().unwrap_or_default().trim();
    let mut parts = line.split_whitespace();
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "响应不是 HTTP。",
        ));
    }
    parts
        .next()
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "响应缺少状态码。"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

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
        // 只有查询串时也要补上 `/`，否则请求行非法。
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
        assert_eq!(host_header(&target), "[::1]:9000");
    }

    #[test]
    fn rejects_unsupported_schemes_and_garbage() {
        assert!(parse_url("ftp://example.com").is_err());
        assert!(parse_url("example.com/x").is_err());
        assert!(parse_url("").is_err());
        assert!(parse_url("https://").is_err());
        assert!(parse_url("http://host:70000").is_err());
        assert!(parse_url("http://[::1").is_err());
        // 多冒号的非 IPv6 地址无法判断端口，必须拒绝。
        assert!(parse_url("http://host:80:90").is_err());
        // 端口 0 不是可连接目标。
        assert!(parse_url("http://host:0").is_err());
    }

    #[test]
    fn host_header_omits_the_default_port() {
        let target = parse_url("https://example.com/x").unwrap();
        assert_eq!(host_header(&target), "example.com");
        let target = parse_url("http://example.com:80/x").unwrap();
        assert_eq!(host_header(&target), "example.com");
        let target = parse_url("http://example.com:81/x").unwrap();
        assert_eq!(host_header(&target), "example.com:81");
    }

    #[test]
    fn parses_a_status_line() {
        assert_eq!(parse_status_line(b"HTTP/1.1 200 OK\r\n\r\n").unwrap(), 200);
        assert_eq!(
            parse_status_line(b"HTTP/1.0 404 Not Found\r\n").unwrap(),
            404
        );
        assert!(parse_status_line(b"garbage").is_err());
        assert!(parse_status_line(b"HTTP/1.1\r\n").is_err());
    }

    #[test]
    fn reports_https_as_unsupported_without_a_client() {
        let report = probe_with("https://example.com", Duration::from_millis(200));
        assert!(!report.ok);
        assert!(report.message.contains("HTTPS"));
    }

    #[test]
    fn rejects_bad_urls_without_touching_the_network() {
        let report = probe("ftp://example.com");
        assert!(!report.ok);
        assert!(report.message.contains("http"));
        assert_eq!(report.ms, 0);
    }

    /// 起一个只回一行的假 HTTP 服务，验证整条探测链路。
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
        let report = probe(&url);
        assert!(report.ok, "{}", report.message);
        assert!(report.message.contains("200"));
    }

    #[test]
    fn reports_a_missing_http_source() {
        let url = spawn_fake_http("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        let report = probe(&url);
        assert!(!report.ok);
        assert!(report.message.contains("404"));
    }

    #[test]
    fn reports_a_server_error() {
        let url = spawn_fake_http("HTTP/1.1 503 Service Unavailable\r\n\r\n");
        let report = probe(&url);
        assert!(!report.ok);
        assert!(report.message.contains("503"));
    }

    #[test]
    fn treats_a_refused_connection_as_a_failed_probe() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let report = probe_with(
            &format!("http://127.0.0.1:{port}/x"),
            Duration::from_millis(500),
        );
        assert!(!report.ok);
        assert!(!report.message.is_empty());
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
        let report = probe_with(
            &format!("http://127.0.0.1:{port}/x"),
            Duration::from_millis(500),
        );
        assert!(!report.ok);
    }
}
