//! Minecraft 服务器列表 Ping（Server List Ping / status 协议）。
//!
//! 只依赖标准库：握手包与状态请求都是几十字节的小包，用 `TcpStream` 直接收发，
//! 不引入额外 HTTP/TLS 依赖。协议参考
//! <https://wiki.vg/Server_List_Ping>。
//!
//! 语义约定：**服务器不可达不算错误**。DNS 失败、拒绝连接、超时都会返回
//! `online = false` 并把原因写进 `error`，因为启动器要在列表里显示"离线"，
//! 而不是弹一个失败对话框。只有地址本身不合法（空主机名）才返回 `Err`。

use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

/// 未写端口时使用的默认端口。
pub const DEFAULT_PORT: u16 = 25565;

/// 默认超时。启动器首页会并发查询多个服务器，因此不宜过长。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(8);

/// 1.7+ 的 status 握手使用的手柄状态值。
const NEXT_STATE_STATUS: i32 = 1;

/// 协议版本号。status 查询不校验它，写当前值即可（1.21.1）。
const PROTOCOL_VERSION: i32 = 767;

/// 单个包的长度上限。
///
/// 真实 status 响应通常在 1–8 KiB（MOTD + 玩家样例 + 模组列表），
/// 32 KiB 已经留了很大余量。超过这个量级说明对端不是 MC 服务，
/// 直接放弃——否则一个恶意服务端可以让进程按它给的 `string_length`
/// 一次分配上百 MB。
const MAX_PACKET_BYTES: usize = 32 * 1024;

/// 主机名的长度上限（协议里是 VarInt 前缀的字符串）。
const MAX_HOST_BYTES: usize = 255;

/// 一次查询的结果。字段与 `ServerPingInfo` DTO 一一对应。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PingReport {
    /// 服务器是否返回了合法的 status 响应。
    pub online: bool,
    /// 在线人数。
    pub players: i64,
    /// 人数上限。
    pub max: i64,
    /// 往返耗时（毫秒）。离线时为 0。
    pub ping: i64,
    /// MOTD 的纯文本形式。
    pub motd: String,
    /// 服务器报告的版本名，例如 `Paper 1.21.1`。
    pub version: String,
    /// 离线原因；在线时为空串。
    pub error: String,
}

impl PingReport {
    fn offline(reason: impl Into<String>) -> Self {
        Self {
            online: false,
            players: 0,
            max: 0,
            ping: 0,
            motd: String::new(),
            version: String::new(),
            error: reason.into(),
        }
    }
}

/// 查询一个服务器地址，例如 `play.mcug.cn:25565` 或 `example.com`。
///
/// 返回 `Err` 只表示地址写法有问题；网络层面的失败会体现在 `PingReport::online`。
pub fn ping(address: &str, timeout: Duration) -> Result<PingReport, String> {
    let (host, port) = split_address(address)?;
    Ok(ping_host(&host, port, timeout))
}

/// 按 `DEFAULT_TIMEOUT` 查询。
pub fn ping_default(address: &str) -> Result<PingReport, String> {
    ping(address, DEFAULT_TIMEOUT)
}

/// 拆分 `host:port`，兼容 IPv6 字面量（`[::1]:25565`）与省略端口。
pub fn split_address(address: &str) -> Result<(String, u16), String> {
    let text = address.trim();
    if text.is_empty() {
        return Err("服务器地址为空。".into());
    }

    // IPv6 字面量必须带方括号，否则冒号无法区分端口。
    if let Some(rest) = text.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .ok_or_else(|| "IPv6 地址缺少右方括号。".to_string())?;
        if host.is_empty() {
            return Err("服务器地址为空。".into());
        }
        let port = match tail.strip_prefix(':') {
            None | Some("") => DEFAULT_PORT,
            Some(value) => parse_port(value)?,
        };
        return Ok((host.to_string(), port));
    }

    match text.rsplit_once(':') {
        // 只有一段冒号才是端口分隔；多段说明是没加方括号的 IPv6，视为非法。
        Some((host, port_text)) if !host.contains(':') => {
            if host.is_empty() {
                return Err("服务器地址缺少主机名。".into());
            }
            Ok((host.to_string(), parse_port(port_text)?))
        }
        Some(_) => Err("IPv6 地址需要用方括号括起来，例如 [::1]:25565。".into()),
        None => Ok((text.to_string(), DEFAULT_PORT)),
    }
}

fn parse_port(text: &str) -> Result<u16, String> {
    // 端口 0 能被 `u16` 解析，但它不是一个可连接的目标端口，
    // 而 `to_socket_addrs` 会把它当成"由系统分配"，行为与用户预期不符。
    match text.parse::<u16>() {
        Ok(0) | Err(_) => Err(format!("端口 `{text}` 不是 1-65535 之间的数字。")),
        Ok(port) => Ok(port),
    }
}

fn ping_host(host: &str, port: u16, timeout: Duration) -> PingReport {
    let started = Instant::now();
    // 总预算：一个地址最多用掉剩余时间。双栈主机名会解析出多个地址，
    // 如果每个都单独给满额超时，最坏情况会翻倍，而首页是并发查询多个服务器的。
    let deadline = started + timeout;

    let addresses = match (host, port).to_socket_addrs() {
        Ok(addresses) => addresses.collect::<Vec<_>>(),
        Err(error) => return PingReport::offline(format!("无法解析主机名：{error}")),
    };
    if addresses.is_empty() {
        return PingReport::offline("主机名没有解析到任何地址。");
    }

    let mut last_error = String::from("连接失败。");
    for address in addresses {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            last_error = "连接超时。".into();
            break;
        }
        match TcpStream::connect_timeout(&address, remaining) {
            Ok(mut stream) => {
                // 读/写也用剩余预算，避免连接很快但读包卡住。
                let remaining = deadline.saturating_duration_since(Instant::now());
                let read_timeout = if remaining.is_zero() {
                    timeout
                } else {
                    remaining
                };
                let _ = stream.set_read_timeout(Some(read_timeout));
                let _ = stream.set_write_timeout(Some(read_timeout));
                match request_status(&mut stream, host, port) {
                    Ok(json) => {
                        let mut report = parse_status(&json);
                        report.ping = started.elapsed().as_millis() as i64;
                        return report;
                    }
                    Err(error) => last_error = describe(&error),
                }
            }
            Err(error) => last_error = describe(&error),
        }
    }
    PingReport::offline(last_error)
}

fn describe(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "连接超时。".into(),
        io::ErrorKind::ConnectionRefused => "服务器拒绝连接。".into(),
        io::ErrorKind::ConnectionReset => "连接被重置。".into(),
        io::ErrorKind::NotFound => "无法解析主机名。".into(),
        _ => format!("连接失败：{error}"),
    }
}

/// 发送握手 + status 请求，返回 status 响应的 JSON 文本。
fn request_status(stream: &mut TcpStream, host: &str, port: u16) -> io::Result<String> {
    if host.len() > MAX_HOST_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "主机名过长。"));
    }

    // 握手包体：packetId=0、协议版本、主机名、端口、下一状态。
    let mut handshake = Vec::with_capacity(host.len() + 16);
    write_varint(&mut handshake, 0x00);
    write_varint(&mut handshake, PROTOCOL_VERSION);
    write_varint(&mut handshake, host.len() as i32);
    handshake.extend_from_slice(host.as_bytes());
    handshake.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut handshake, NEXT_STATE_STATUS);

    let mut packet = Vec::with_capacity(handshake.len() + 5);
    write_varint(&mut packet, handshake.len() as i32);
    packet.extend_from_slice(&handshake);
    // 状态请求：空包体，只有 packetId=0。
    write_varint(&mut packet, 1);
    write_varint(&mut packet, 0x00);

    stream.write_all(&packet)?;
    stream.flush()?;

    let length = read_varint(stream)?;
    if length < 0 || length as usize > MAX_PACKET_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "响应包长度异常。",
        ));
    }

    // 包体 = packetId(VarInt) + stringLength(VarInt) + string。
    // 三段消耗的字节数必须正好等于 `length`，否则对端在撒谎。
    let mut body = CountingReader::new(stream);
    let packet_id = read_varint(&mut body)?;
    if packet_id != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "响应不是 status 包。",
        ));
    }
    let string_length = read_varint(&mut body)?;
    if string_length < 0 || string_length as usize > MAX_PACKET_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "status 字符串长度异常。",
        ));
    }
    let mut buffer = vec![0u8; string_length as usize];
    body.read_exact(&mut buffer)?;
    if body.consumed != length as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "status 包体长度不符：声明 {length} 字节，实际 {} 字节。",
                body.consumed
            ),
        ));
    }
    String::from_utf8(buffer)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "status 不是合法 UTF-8。"))
}

/// 记录已读字节数的 `Read` 包装，用于校验包体长度。
struct CountingReader<'a> {
    inner: &'a mut TcpStream,
    consumed: usize,
}

impl<'a> CountingReader<'a> {
    fn new(inner: &'a mut TcpStream) -> Self {
        Self { inner, consumed: 0 }
    }
}

impl std::io::Read for CountingReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.consumed += read;
        Ok(read)
    }
}

/// 把 status JSON 转成 `PingReport`。缺字段按 0 / 空串处理，
/// 因为不同服务端（Paper、Fabric、代理）的字段完整度差别很大。
///
/// 但**顶层必须是对象，且至少含 `version` 或 `description` 之一**：
/// 只要"能解析成 JSON"就报在线的话，`{}`、`null`、`123`、`[]` 都会显示成
/// 「在线 · 0/0」，把一台不是 MC 的服务当成服务器。
fn parse_status(json: &str) -> PingReport {
    let value: serde_json::Value = match serde_json::from_str(json) {
        Ok(value) => value,
        Err(error) => return PingReport::offline(format!("status 不是合法 JSON：{error}")),
    };
    let Some(object) = value.as_object() else {
        return PingReport::offline("status 不是 JSON 对象。");
    };
    if !object.contains_key("version") && !object.contains_key("description") {
        return PingReport::offline(
            "status 缺少 version 与 description，不像是 Minecraft 服务器。",
        );
    }

    let players = value
        .get("players")
        .and_then(|players| players.get("online"))
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0);
    let max = value
        .get("players")
        .and_then(|players| players.get("max"))
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0);
    let version = value
        .get("version")
        .and_then(|version| version.get("name"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let motd = value
        .get("description")
        .map(flatten_chat)
        .unwrap_or_default();

    PingReport {
        online: true,
        players,
        max,
        ping: 0,
        motd,
        version,
        error: String::new(),
    }
}

/// 把聊天组件压平成纯文本。`description` 可能是字符串，也可能是
/// `{text, extra: [...]}` 组件树（1.16+ 的常见形式）。
fn flatten_chat(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Array(items) => items.iter().map(flatten_chat).collect(),
        serde_json::Value::Object(map) => {
            let mut text = map.get("text").map(flatten_chat).unwrap_or_default();
            if let Some(extra) = map.get("extra") {
                text.push_str(&flatten_chat(extra));
            }
            text
        }
        _ => String::new(),
    }
}

fn write_varint(out: &mut Vec<u8>, mut value: i32) {
    loop {
        let byte = (value & 0x7F) as u8;
        value = ((value as u32) >> 7) as i32;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn read_varint(stream: &mut impl Read) -> io::Result<i32> {
    let mut result: u32 = 0;
    for index in 0..5 {
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte)?;
        // 第 5 个字节只能携带低 4 位：协议里的 VarInt 是 32 位有符号数，
        // 高位必须为 0。否则 `FF FF FF FF 7F` 这种畸形编码会被静默接受，
        // 左移后高位被截断，解出一个看似合法其实错误的值。
        if index == 4 && byte[0] & 0xF0 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "VarInt 超出 32 位范围。",
            ));
        }
        result |= ((byte[0] & 0x7F) as u32) << (7 * index);
        if byte[0] & 0x80 == 0 {
            return Ok(result as i32);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "VarInt 超过 5 个字节。",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn varint_round_trips_through_the_wire_format() {
        for value in [0, 1, 127, 128, 255, 300, 25565, 767, 2097151, i32::MAX] {
            let mut buffer = Vec::new();
            write_varint(&mut buffer, value);
            assert!(buffer.len() <= 5, "{value} 编码成 {} 字节", buffer.len());

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let sender = buffer.clone();
            thread::spawn(move || {
                let mut stream = TcpStream::connect(address).unwrap();
                stream.write_all(&sender).unwrap();
            });
            let (mut received, _) = listener.accept().unwrap();
            assert_eq!(read_varint(&mut received).unwrap(), value);
        }
    }

    /// 第 5 个字节的高位必须为 0。`FF FF FF FF 7F` 是畸形编码，
    /// 静默接受会解出一个看似合法其实错误的值。
    #[test]
    fn rejects_a_varint_that_overflows_32_bits() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(&[0xFF, 0xFF, 0xFF, 0xFF, 0x7F]).unwrap();
        });
        let (mut received, _) = listener.accept().unwrap();
        assert!(read_varint(&mut received).is_err());
    }

    /// 6 个字节全是续位也必须拒绝。
    #[test]
    fn rejects_a_varint_longer_than_five_bytes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream
                .write_all(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01])
                .unwrap();
        });
        let (mut received, _) = listener.accept().unwrap();
        assert!(read_varint(&mut received).is_err());
    }

    #[test]
    fn splits_host_and_port() {
        assert_eq!(
            split_address("play.mcug.cn:25565").unwrap(),
            ("play.mcug.cn".into(), 25565)
        );
        assert_eq!(
            split_address("example.com").unwrap(),
            ("example.com".into(), 25565)
        );
        assert_eq!(
            split_address("  127.0.0.1:25566 ").unwrap(),
            ("127.0.0.1".into(), 25566)
        );
        assert_eq!(split_address("[::1]:25567").unwrap(), ("::1".into(), 25567));
        assert_eq!(split_address("[::1]").unwrap(), ("::1".into(), 25565));
    }

    #[test]
    fn rejects_malformed_addresses() {
        assert!(split_address("").is_err());
        assert!(split_address("   ").is_err());
        assert!(split_address(":25565").is_err());
        assert!(split_address("host:port").is_err());
        assert!(split_address("host:70000").is_err());
        assert!(split_address("[::1").is_err());
        // 未加方括号的 IPv6 无法区分端口，必须拒绝而不是猜。
        assert!(split_address("::1:25565").is_err());
        // 端口 0 能被 u16 解析，但不是可连接的目标端口。
        assert!(split_address("host:0").is_err());
        assert!(split_address("[::1]:0").is_err());
    }

    #[test]
    fn flattens_plain_string_motd() {
        let value = serde_json::json!({"description": "欢迎来到 MCUG"});
        assert_eq!(flatten_chat(&value["description"]), "欢迎来到 MCUG");
    }

    #[test]
    fn flattens_component_motd() {
        let value = serde_json::json!({
            "description": {
                "text": "第一行",
                "extra": [{"text": " · 第二行"}, {"text": "", "extra": [{"text": "尾巴"}]}]
            }
        });
        assert_eq!(flatten_chat(&value["description"]), "第一行 · 第二行尾巴");
    }

    #[test]
    fn parses_a_full_status_payload() {
        let json = r#"{
            "version": {"name": "Paper 1.21.1", "protocol": 767},
            "players": {"online": 12, "max": 100},
            "description": {"text": "MCUG 生存服"}
        }"#;
        let report = parse_status(json);
        assert!(report.online);
        assert_eq!(report.players, 12);
        assert_eq!(report.max, 100);
        assert_eq!(report.version, "Paper 1.21.1");
        assert_eq!(report.motd, "MCUG 生存服");
        assert!(report.error.is_empty());
    }

    #[test]
    fn tolerates_a_status_payload_without_optional_fields() {
        let report = parse_status(r#"{"description":"极简服务端"}"#);
        assert!(report.online);
        assert_eq!(report.players, 0);
        assert_eq!(report.max, 0);
        assert_eq!(report.version, "");
        assert_eq!(report.motd, "极简服务端");
    }

    #[test]
    fn reports_invalid_json_as_offline() {
        let report = parse_status("not json");
        assert!(!report.online);
        assert!(report.error.contains("JSON"));
    }

    /// 能解析成 JSON 不等于就是 MC 服务器。空对象、null、数字、数组
    /// 都不该被当成「在线 · 0/0」。
    #[test]
    fn rejects_json_that_is_not_a_status_payload() {
        for payload in ["{}", "null", "123", "[]", "\"text\"", r#"{"foo":1}"#] {
            let report = parse_status(payload);
            assert!(!report.online, "{payload} 不该被判为在线");
            assert!(!report.error.is_empty());
        }
    }

    /// 起一个只说 status 协议的假服务端，验证整条握手链路。
    fn spawn_fake_server(json: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            // 握手包
            let _ = read_varint(&mut stream);
            let _ = read_varint(&mut stream);
            let _ = read_varint(&mut stream);
            let host_len = read_varint(&mut stream).unwrap_or(0);
            let mut host = vec![0u8; host_len.max(0) as usize];
            let _ = stream.read_exact(&mut host);
            let mut port = [0u8; 2];
            let _ = stream.read_exact(&mut port);
            let _ = read_varint(&mut stream);
            // 状态请求包
            let _ = read_varint(&mut stream);
            let _ = read_varint(&mut stream);

            let mut body = Vec::new();
            write_varint(&mut body, 0x00);
            write_varint(&mut body, json.len() as i32);
            body.extend_from_slice(json.as_bytes());
            let mut packet = Vec::new();
            write_varint(&mut packet, body.len() as i32);
            packet.extend_from_slice(&body);
            let _ = stream.write_all(&packet);
            let _ = stream.flush();
        });
        address
    }

    #[test]
    fn pings_a_local_server_end_to_end() {
        let address = spawn_fake_server(
            r#"{"version":{"name":"Fabric 1.21.1"},"players":{"online":3,"max":20},"description":"本地测试服"}"#,
        );
        let report = ping(&address, Duration::from_secs(5)).unwrap();
        assert!(report.online, "{}", report.error);
        assert_eq!(report.players, 3);
        assert_eq!(report.max, 20);
        assert_eq!(report.version, "Fabric 1.21.1");
        assert_eq!(report.motd, "本地测试服");
        assert!(report.error.is_empty());
    }

    #[test]
    fn treats_a_refused_connection_as_offline() {
        // 先占用再释放，拿到一个确定没人监听的端口。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        drop(listener);

        let report = ping(&address, Duration::from_millis(800)).unwrap();
        assert!(!report.online);
        assert!(!report.error.is_empty());
        assert_eq!(report.players, 0);
    }

    #[test]
    fn treats_a_non_minecraft_peer_as_offline() {
        // 接受连接但立刻关闭，模拟"这个端口不是 MC 服务"。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                drop(stream);
            }
        });

        let report = ping(&address, Duration::from_millis(800)).unwrap();
        assert!(!report.online);
        assert!(!report.error.is_empty());
    }

    #[test]
    fn refuses_an_oversized_status_string_before_allocating() {
        // 恶意服务端声称有 1 GiB 的 status 字符串；必须在分配之前拒绝。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = read_varint(&mut stream);
                let _ = read_varint(&mut stream);
                let _ = read_varint(&mut stream);
                let host_len = read_varint(&mut stream).unwrap_or(0);
                let mut host = vec![0u8; host_len.max(0) as usize];
                let _ = stream.read_exact(&mut host);
                let mut port = [0u8; 2];
                let _ = stream.read_exact(&mut port);
                let _ = read_varint(&mut stream);
                let _ = read_varint(&mut stream);
                let _ = read_varint(&mut stream);

                let mut body = Vec::new();
                write_varint(&mut body, 0x00);
                // 1 GiB，远超 MAX_PACKET_BYTES。
                write_varint(&mut body, 1024 * 1024 * 1024);
                let mut packet = Vec::new();
                write_varint(&mut packet, body.len() as i32);
                packet.extend_from_slice(&body);
                let _ = stream.write_all(&packet);
                let _ = stream.flush();
            }
        });

        let report = ping(&address, Duration::from_millis(800)).unwrap();
        assert!(!report.online);
        assert!(!report.error.is_empty());
    }

    /// 包体长度声明必须与实际内容一致，否则对端在撒谎。
    #[test]
    fn rejects_a_status_packet_whose_length_disagrees_with_its_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            // 吞掉握手与请求
            let _ = read_varint(&mut stream);
            let _ = read_varint(&mut stream);
            let _ = read_varint(&mut stream);
            let host_len = read_varint(&mut stream).unwrap_or(0);
            let mut host = vec![0u8; host_len.max(0) as usize];
            let _ = stream.read_exact(&mut host);
            let mut port = [0u8; 2];
            let _ = stream.read_exact(&mut port);
            let _ = read_varint(&mut stream);
            let _ = read_varint(&mut stream);
            let _ = read_varint(&mut stream);

            let json = r#"{"description":"x"}"#;
            let mut body = Vec::new();
            write_varint(&mut body, 0x00);
            write_varint(&mut body, json.len() as i32);
            body.extend_from_slice(json.as_bytes());

            let mut packet = Vec::new();
            // 故意多声明 10 个字节。
            write_varint(&mut packet, body.len() as i32 + 10);
            packet.extend_from_slice(&body);
            let _ = stream.write_all(&packet);
            let _ = stream.flush();
        });

        let report = ping(&address, Duration::from_millis(800)).unwrap();
        assert!(!report.online);
        assert!(
            report.error.contains("长度") || report.error.contains("不是"),
            "意外的错误信息：{}",
            report.error
        );
    }

    /// 双栈主机名会解析出多个地址。每个地址不能各拿一份完整超时，
    /// 否则总耗时翻倍——首页是并发 ping 多个服务器的。
    #[test]
    fn the_timeout_is_a_total_budget_not_a_per_address_budget() {
        // localhost 通常同时解析出 127.0.0.1 与 ::1。
        let addresses = ("localhost", 9u16)
            .to_socket_addrs()
            .map(|iter| iter.count());
        let Ok(count) = addresses else {
            return; // 环境没有 localhost 时跳过，不算失败。
        };
        if count < 2 {
            return; // 单地址环境无法验证这一点。
        }

        let budget = Duration::from_millis(700);
        let started = Instant::now();
        let report = ping("localhost:9", budget).unwrap();
        let elapsed = started.elapsed();

        assert!(!report.online);
        // 允许调度抖动，但不能接近 budget 的倍数。
        assert!(
            elapsed < budget * 2,
            "耗时 {elapsed:?} 超过了单份预算 {budget:?} 的两倍（解析出 {count} 个地址）"
        );
    }
}
