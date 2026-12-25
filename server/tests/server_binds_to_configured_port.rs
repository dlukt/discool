use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU16, Ordering},
    time::{Duration, Instant},
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{sleep, timeout},
};

fn server_exe() -> &'static str {
    option_env!("CARGO_BIN_EXE_discool-server")
        .or(option_env!("CARGO_BIN_EXE_discool_server"))
        .expect("cargo should set CARGO_BIN_EXE_<bin-name> for integration tests")
}

// Avoid the default Linux ephemeral port range (often starts at 32768), since it can cause
// rare test flakes when an outgoing connection grabs the port between "pick" and "bind".
static NEXT_PORT: AtomicU16 = AtomicU16::new(20_000);

fn pick_free_port() -> u16 {
    loop {
        let port = NEXT_PORT.fetch_add(1, Ordering::Relaxed);
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

fn new_temp_dir() -> PathBuf {
    // A timestamp is not unique enough: parallel tests can read the same value and would then
    // share a config file, database and port.
    let dir = std::env::temp_dir().join(format!("discool-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir).unwrap();
    dir
}

struct TestServer {
    child: Child,
    dir: PathBuf,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn spawn_server(dir: &Path, configure: impl FnOnce(&mut Command)) -> TestServer {
    let mut cmd = Command::new(server_exe());
    cmd.current_dir(dir)
        // With `log.level = "warn"`, successful startup should be quiet, but failures are visible.
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    configure(&mut cmd);

    let child = cmd.spawn().unwrap();
    TestServer {
        child,
        dir: dir.to_path_buf(),
    }
}

fn startup_wait_timeout() -> Duration {
    if std::env::var_os("CI").is_some() {
        Duration::from_secs(15)
    } else {
        Duration::from_secs(5)
    }
}

async fn wait_for_bind(child: &mut Child, addr: &str) {
    let mut remaining = startup_wait_timeout();
    loop {
        if let Ok(stream) = TcpStream::connect(addr).await {
            drop(stream);
            if let Some(status) = child.try_wait().unwrap() {
                panic!("server exited early with status {status}");
            }
            break;
        }

        if let Some(status) = child.try_wait().unwrap() {
            panic!("server exited early with status {status}");
        }

        if remaining.is_zero() {
            panic!("timed out waiting for server to bind to {addr}");
        }

        let step = Duration::from_millis(25);
        sleep(step).await;
        remaining = remaining.saturating_sub(step);
    }
}

async fn http_status(addr: &str, path: &str) -> u16 {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    let res = String::from_utf8_lossy(&buf);

    let status_line = res.lines().next().unwrap_or("");
    status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0)
}

async fn http_response(addr: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_response_with_bearer(addr: &str, path: &str, token: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn websocket_upgrade_response(addr: &str, path: &str, bearer_token: Option<&str>) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade, close\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n"
    );
    if let Some(token) = bearer_token {
        req.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    loop {
        let mut chunk = [0_u8; 1024];
        let read_result = timeout(Duration::from_secs(2), stream.read(&mut chunk)).await;
        match read_result {
            Ok(Ok(0)) => break,
            Ok(Ok(bytes_read)) => {
                buf.extend_from_slice(&chunk[..bytes_read]);
                if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Ok(Err(_)) | Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

async fn websocket_connect(
    addr: &str,
    path: &str,
    bearer_token: Option<&str>,
) -> (TcpStream, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n"
    );
    if let Some(token) = bearer_token {
        req.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();

    // Stop exactly at the end of the headers. The server may send its first frame together with
    // the response, and reading further would swallow it.
    let mut buf = Vec::new();
    while !buf.ends_with(b"\r\n\r\n") {
        match timeout(Duration::from_secs(2), stream.read_u8()).await {
            Ok(Ok(byte)) => buf.push(byte),
            Ok(Err(_)) | Err(_) => break,
        }
    }

    (stream, String::from_utf8_lossy(&buf).to_string())
}

async fn websocket_send_text_frame(stream: &mut TcpStream, payload: &str) {
    let payload_bytes = payload.as_bytes();
    let payload_len = payload_bytes.len();
    let mut frame = Vec::with_capacity(payload_len + 16);
    frame.push(0x81);

    if payload_len < 126 {
        frame.push(0x80 | payload_len as u8);
    } else if payload_len <= u16::MAX as usize {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload_len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(payload_len as u64).to_be_bytes());
    }

    let mask = [0x11, 0x22, 0x33, 0x44];
    frame.extend_from_slice(&mask);
    for (index, byte) in payload_bytes.iter().enumerate() {
        frame.push(byte ^ mask[index % 4]);
    }

    stream.write_all(&frame).await.unwrap();
}

async fn websocket_read_text_frame(stream: &mut TcpStream, timeout_ms: u64) -> Option<String> {
    let mut first_two_bytes = [0_u8; 2];
    timeout(
        Duration::from_millis(timeout_ms),
        stream.read_exact(&mut first_two_bytes),
    )
    .await
    .ok()?
    .ok()?;

    let opcode = first_two_bytes[0] & 0x0f;
    let masked = (first_two_bytes[1] & 0x80) != 0;
    let mut payload_len = (first_two_bytes[1] & 0x7f) as usize;

    if payload_len == 126 {
        let mut len_bytes = [0_u8; 2];
        timeout(
            Duration::from_millis(timeout_ms),
            stream.read_exact(&mut len_bytes),
        )
        .await
        .ok()?
        .ok()?;
        payload_len = u16::from_be_bytes(len_bytes) as usize;
    } else if payload_len == 127 {
        let mut len_bytes = [0_u8; 8];
        timeout(
            Duration::from_millis(timeout_ms),
            stream.read_exact(&mut len_bytes),
        )
        .await
        .ok()?
        .ok()?;
        payload_len = usize::try_from(u64::from_be_bytes(len_bytes)).ok()?;
    }

    let mut mask = [0_u8; 4];
    if masked {
        timeout(
            Duration::from_millis(timeout_ms),
            stream.read_exact(&mut mask),
        )
        .await
        .ok()?
        .ok()?;
    }

    let mut payload = vec![0_u8; payload_len];
    timeout(
        Duration::from_millis(timeout_ms),
        stream.read_exact(&mut payload),
    )
    .await
    .ok()?
    .ok()?;

    if masked {
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
    }

    match opcode {
        0x01 => String::from_utf8(payload).ok(),
        0x08 => None,
        _ => None,
    }
}

async fn websocket_read_json_with_op(
    stream: &mut TcpStream,
    op: &str,
    total_timeout_ms: u64,
) -> Option<serde_json::Value> {
    websocket_read_json_with_any_op(stream, &[op], total_timeout_ms).await
}

/// Returns the next event with one of `ops`. Needed for events whose relative order is not fixed,
/// since events with any other op are dropped.
async fn websocket_read_json_with_any_op(
    stream: &mut TcpStream,
    ops: &[&str],
    total_timeout_ms: u64,
) -> Option<serde_json::Value> {
    let deadline = Instant::now() + Duration::from_millis(total_timeout_ms);
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let remaining_ms = (remaining.as_millis().min(u64::MAX as u128) as u64).max(250);
        if let Some(message) = websocket_read_text_frame(stream, remaining_ms).await {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&message) else {
                continue;
            };
            if ops.iter().any(|op| value["op"] == *op) {
                return Some(value);
            }
        }
    }
    None
}

async fn http_post(addr: &str, path: &str, json_body: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len(),
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_delete(addr: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!("DELETE {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_get_with_bearer(addr: &str, path: &str, token: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_post_with_bearer(addr: &str, path: &str, json_body: &str, token: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len(),
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_patch_with_bearer(addr: &str, path: &str, json_body: &str, token: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "PATCH {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len(),
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_put_with_bearer(addr: &str, path: &str, json_body: &str, token: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "PUT {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len(),
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_delete_with_bearer(addr: &str, path: &str, token: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "DELETE {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_delete_with_bearer_and_json(
    addr: &str,
    path: &str,
    json_body: &str,
    token: &str,
) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "DELETE {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len(),
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_post_multipart_with_bearer(
    addr: &str,
    path: &str,
    boundary: &str,
    body: &[u8],
    token: &str,
) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let headers = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len(),
    );
    stream.write_all(headers.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).to_string()
}

async fn http_post_bytes_with_bearer(
    addr: &str,
    path: &str,
    json_body: &str,
    token: &str,
) -> Vec<u8> {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len(),
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    buf
}

async fn http_get_bytes_with_bearer(addr: &str, path: &str, token: &str) -> Vec<u8> {
    let mut stream = TcpStream::connect(addr).await.unwrap();

    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    buf
}

fn response_header_and_body_bytes(res: &[u8]) -> (String, &[u8]) {
    let header_end = res
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or(res.len());
    let header = String::from_utf8_lossy(&res[..header_end]).to_string();
    let body = res.get((header_end + 4)..).unwrap_or_default();
    (header, body)
}

async fn try_http_status(addr: &str, path: &str) -> std::io::Result<u16> {
    let mut stream = TcpStream::connect(addr).await?;

    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await?;

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await?;
    Ok(response_status(&String::from_utf8_lossy(&buf)))
}

fn response_status(res: &str) -> u16 {
    let status_line = res.lines().next().unwrap_or("");
    status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0)
}

fn response_header(res: &str, header_name: &str) -> Option<String> {
    let name = header_name.to_ascii_lowercase();
    for line in res.lines().skip(1) {
        if line.trim().is_empty() {
            break;
        }

        let (key, value) = line.split_once(':')?;
        if key.trim().eq_ignore_ascii_case(&name) {
            return Some(value.trim().to_string());
        }
    }
    None
}

fn response_body(res: &str) -> &str {
    res.split("\r\n\r\n").nth(1).unwrap_or("")
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

async fn wait_for_http_status(child: &mut Child, addr: &str, path: &str, expected: u16) {
    let mut remaining = startup_wait_timeout();
    loop {
        match try_http_status(addr, path).await {
            Ok(status) if status == expected => break,
            Ok(_) | Err(_) => {}
        }

        if let Some(status) = child.try_wait().unwrap() {
            panic!("server exited early with status {status}");
        }

        if remaining.is_zero() {
            panic!("timed out waiting for {path} to return {expected}");
        }

        let step = Duration::from_millis(25);
        sleep(step).await;
        remaining = remaining.saturating_sub(step);
    }
}

/// Nothing answers here (the discard port), so tests neither depend on a public STUN server nor
/// pass only because one replied: voice has to work without it.
const SILENT_STUN_URL: &str = "stun:127.0.0.1:9";

fn write_server_config(path: &Path, host: &str, port: u16, metrics_enabled: Option<bool>) {
    write_server_config_with_db_url(path, host, port, metrics_enabled, "sqlite::memory:");
}

fn did_for_signing_key(secret: [u8; 32]) -> String {
    let signing = ed25519_dalek::SigningKey::from_bytes(&secret);
    let public = signing.verifying_key().to_bytes();

    let mut bytes = Vec::with_capacity(34);
    bytes.extend_from_slice(&[0xed, 0x01]);
    bytes.extend_from_slice(&public);
    format!("did:key:z{}", bs58::encode(bytes).into_string())
}

async fn register_and_authenticate(addr: &str, username: &str, secret: [u8; 32]) -> String {
    use ed25519_dalek::Signer;
    use serde_json::json;

    let did_key = did_for_signing_key(secret);

    let register = json!({ "did_key": did_key, "username": username }).to_string();
    let res = http_post(addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap();

    let signing = ed25519_dalek::SigningKey::from_bytes(&secret);
    let sig = signing.sign(challenge.as_bytes()).to_bytes();
    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();
    let res = http_post(addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    value["data"]["token"].as_str().unwrap().to_string()
}

async fn user_id_by_username(pool: &sqlx::SqlitePool, username: &str) -> String {
    sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind(username)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn add_guild_member(pool: &sqlx::SqlitePool, guild_id: &str, user_id: &str) {
    sqlx::query(
        "INSERT OR IGNORE INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
         VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(guild_id)
    .bind(user_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(pool)
    .await
    .unwrap();
}

/// The smallest upload the server takes for a PNG; `marker` tells images apart.
fn png_bytes(marker: u8) -> Vec<u8> {
    vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, marker]
}

async fn upload_png(addr: &str, path: &str, field: &str, marker: u8, token: &str) -> String {
    let boundary = "----discool-boundary";
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\n"
    )
    .into_bytes();
    body.extend(png_bytes(marker));
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    http_post_multipart_with_bearer(addr, path, boundary, &body, token).await
}

fn write_server_config_with_db_url(
    path: &Path,
    host: &str,
    port: u16,
    metrics_enabled: Option<bool>,
    db_url: &str,
) {
    let mut cfg = format!(
        "[server]\nhost = \"{host}\"\nport = {port}\n\n[log]\nlevel = \"warn\"\nformat = \"json\"\n\n[database]\nurl = \"{db_url}\"\nmax_connections = 1\n\n[voice]\nstun_urls = [\"{SILENT_STUN_URL}\"]\n"
    );

    if let Some(enabled) = metrics_enabled {
        cfg.push_str("\n[metrics]\n");
        cfg.push_str(&format!("enabled = {enabled}\n"));
    }

    fs::write(path, cfg).unwrap();
}

fn write_p2p_identity(path: &Path) -> String {
    let keypair = libp2p::identity::Keypair::generate_ed25519();
    let peer_id = keypair.public().to_peer_id().to_string();
    let bytes = keypair.to_protobuf_encoding().unwrap();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
    peer_id
}

fn write_server_config_with_p2p(
    path: &Path,
    host: &str,
    port: u16,
    db_url: &str,
    p2p_host: &str,
    p2p_port: u16,
    identity_key_path: &str,
    bootstrap_peers: &[String],
) {
    let mut cfg = format!(
        "[server]\nhost = \"{host}\"\nport = {port}\n\n[log]\nlevel = \"warn\"\nformat = \"json\"\n\n[database]\nurl = \"{db_url}\"\nmax_connections = 1\n\n[p2p]\nenabled = true\nlisten_host = \"{p2p_host}\"\nlisten_port = {p2p_port}\nidentity_key_path = \"{identity_key_path}\"\ndiscovery_retry_initial_secs = 1\ndiscovery_retry_max_secs = 4\ndiscovery_retry_jitter_millis = 0\ndiscovery_refresh_interval_secs = 1\n"
    );
    if bootstrap_peers.is_empty() {
        cfg.push_str("bootstrap_peers = []\n");
    } else {
        let joined = bootstrap_peers
            .iter()
            .map(|peer| format!("\"{peer}\""))
            .collect::<Vec<_>>()
            .join(", ");
        cfg.push_str(&format!("bootstrap_peers = [{joined}]\n"));
    }
    fs::write(path, cfg).unwrap();
}

#[tokio::test]
async fn server_binds_to_port_from_config_toml() {
    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_bind(&mut server.child, &addr).await;
}

#[tokio::test]
async fn healthz_returns_200() {
    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_bind(&mut server.child, &addr).await;

    assert_eq!(http_status(&addr, "/healthz").await, 200);
}

#[tokio::test]
async fn readyz_returns_200_with_expected_json() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_bind(&mut server.child, &addr).await;

    let res = http_response(&addr, "/readyz").await;
    assert_eq!(response_status(&res), 200);

    let body = response_body(&res);
    let value: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(
        value,
        json!({
            "status": "ready",
            "checks": {
                "database": "connected",
                "migrations": "applied"
            }
        })
    );
}

#[tokio::test]
async fn metrics_returns_404_when_not_configured() {
    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_bind(&mut server.child, &addr).await;

    assert_eq!(http_status(&addr, "/metrics").await, 404);
}

#[tokio::test]
async fn metrics_returns_200_text_plain_when_enabled() {
    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, Some(true));

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_bind(&mut server.child, &addr).await;

    // Hit some routes first; health endpoints should NOT be tracked by metrics.
    assert_eq!(http_status(&addr, "/healthz").await, 200);
    assert_eq!(http_status(&addr, "/readyz").await, 200);
    assert_eq!(http_status(&addr, "/api/v1/ping").await, 200);

    let res = http_response(&addr, "/metrics").await;
    assert_eq!(response_status(&res), 200);

    let content_type = response_header(&res, "content-type").unwrap_or_default();
    assert!(
        content_type.starts_with("text/plain"),
        "unexpected content-type: {content_type}"
    );

    let body = response_body(&res);
    assert!(
        body.contains("axum_http_requests_total"),
        "missing axum http request counter"
    );
    assert!(
        body.contains("axum_http_requests_duration_seconds"),
        "missing axum http request duration histogram"
    );
    assert!(body.contains("discool_info"), "missing discool_info gauge");
    assert!(
        body.contains("discool_db_pool_connections"),
        "missing discool_db_pool_connections gauge"
    );
    assert!(
        body.contains("discool_uptime_seconds"),
        "missing discool_uptime_seconds gauge"
    );
    assert!(
        !body.contains("/healthz") && !body.contains("/readyz") && !body.contains("/metrics"),
        "health/metrics endpoints should not be tracked in metrics output"
    );
}

#[tokio::test]
async fn cold_start_readyz_is_under_5_seconds() {
    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let start = Instant::now();
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let elapsed = start.elapsed();
    assert!(
        elapsed <= Duration::from_secs(5),
        "expected /readyz to return 200 within 5s; took {elapsed:?}"
    );
}

#[tokio::test]
async fn server_stays_up_when_p2p_startup_fails() {
    let port = pick_free_port();

    let dir = new_temp_dir();
    let cfg_path = dir.join("config.toml");
    write_server_config(&cfg_path, "127.0.0.1", port, None);

    let mut cfg = fs::read_to_string(&cfg_path).unwrap();
    cfg.push_str("\n[p2p]\nlisten_host = \"not-an-ip\"\n");
    fs::write(&cfg_path, cfg).unwrap();

    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    assert_eq!(http_status(&addr, "/healthz").await, 200);
    assert_eq!(http_status(&addr, "/readyz").await, 200);
}

#[tokio::test]
async fn server_stays_up_with_unreachable_bootstrap_peer() {
    use serde_json::json;

    let port = pick_free_port();
    let p2p_port = pick_free_port();

    let dir = new_temp_dir();
    let bootstrap_identity_path = dir.join("bootstrap-peer.key");
    let bootstrap_peer_id = write_p2p_identity(&bootstrap_identity_path);
    let bootstrap_addr = format!(
        "/ip4/127.0.0.1/tcp/{}/p2p/{}",
        pick_free_port(),
        bootstrap_peer_id
    );

    write_server_config_with_p2p(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        "sqlite::memory:",
        "127.0.0.1",
        p2p_port,
        "./data/p2p/identity.key",
        &[bootstrap_addr],
    );

    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "instance_name": "My Instance"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);

    let token = register_and_authenticate(&addr, "tomas", [3u8; 32]).await;

    sleep(Duration::from_secs(3)).await;

    let res = http_response_with_bearer(&addr, "/api/v1/admin/health", &token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let data = value.get("data").and_then(|v| v.as_object()).unwrap();
    assert_eq!(data.get("p2p_connection_count"), Some(&json!(0)));
    assert_eq!(data.get("p2p_discovered_instances"), Some(&json!(0)));
    assert_eq!(data.get("p2p_message_rate_per_minute"), Some(&json!(0.0)));
    assert_eq!(data.get("p2p_rejected_total"), Some(&json!(0)));
    assert_eq!(data.get("p2p_throttled_total"), Some(&json!(0)));
    assert_eq!(data.get("p2p_discovery_enabled"), Some(&json!(true)));
    assert_eq!(data.get("p2p_discovery_label"), Some(&json!("Enabled")));

    assert_eq!(http_status(&addr, "/healthz").await, 200);
    assert_eq!(http_status(&addr, "/readyz").await, 200);
}

#[tokio::test]
async fn p2p_bootstrap_discovers_other_instance_within_startup_window() {
    use serde_json::json;

    let server_a_port = pick_free_port();
    let server_b_port = pick_free_port();
    let p2p_a_port = pick_free_port();
    let p2p_b_port = pick_free_port();

    let dir_a = new_temp_dir();
    let dir_b = new_temp_dir();

    let peer_id_a = write_p2p_identity(&dir_a.join("data/p2p/identity.key"));
    let _peer_id_b = write_p2p_identity(&dir_b.join("data/p2p/identity.key"));

    write_server_config_with_p2p(
        &dir_a.join("config.toml"),
        "127.0.0.1",
        server_a_port,
        "sqlite::memory:",
        "127.0.0.1",
        p2p_a_port,
        "./data/p2p/identity.key",
        &[],
    );

    let bootstrap_addr = format!("/ip4/127.0.0.1/tcp/{p2p_a_port}/p2p/{peer_id_a}");
    write_server_config_with_p2p(
        &dir_b.join("config.toml"),
        "127.0.0.1",
        server_b_port,
        "sqlite::memory:",
        "127.0.0.1",
        p2p_b_port,
        "./data/p2p/identity.key",
        &[bootstrap_addr],
    );

    let mut server_a = spawn_server(&dir_a, |_| {});
    let addr_a = format!("127.0.0.1:{server_a_port}");
    wait_for_http_status(&mut server_a.child, &addr_a, "/readyz", 200).await;

    let mut server_b = spawn_server(&dir_b, |_| {});
    let addr_b = format!("127.0.0.1:{server_b_port}");
    wait_for_http_status(&mut server_b.child, &addr_b, "/readyz", 200).await;

    let setup_a = json!({
        "admin_username": "bootstrap-admin",
        "instance_name": "Bootstrap Instance"
    })
    .to_string();
    let res = http_post(&addr_a, "/api/v1/instance/setup", &setup_a).await;
    assert_eq!(response_status(&res), 200);

    let setup_b = json!({
        "admin_username": "tomas",
        "instance_name": "Joining Instance"
    })
    .to_string();
    let res = http_post(&addr_b, "/api/v1/instance/setup", &setup_b).await;
    assert_eq!(response_status(&res), 200);

    let token = register_and_authenticate(&addr_b, "tomas", [4u8; 32]).await;

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut discovered = false;
    while Instant::now() < deadline {
        let res = http_response_with_bearer(&addr_b, "/api/v1/admin/health", &token).await;
        if response_status(&res) == 200 {
            let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
            let data = value.get("data").and_then(|v| v.as_object()).unwrap();
            let connection_count = data
                .get("p2p_connection_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let discovered_instances = data
                .get("p2p_discovered_instances")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if connection_count >= 1 && discovered_instances >= 1 {
                discovered = true;
                break;
            }
        }
        sleep(Duration::from_millis(200)).await;
    }

    assert!(
        discovered,
        "expected discovery to report at least one connection and one discovered instance within 20 seconds"
    );
}

#[tokio::test]
async fn p2p_discovery_disabled_runs_unlisted_without_bootstrap_advertisement() {
    use serde_json::json;

    let server_a_port = pick_free_port();
    let server_b_port = pick_free_port();
    let p2p_a_port = pick_free_port();
    let p2p_b_port = pick_free_port();

    let dir_a = new_temp_dir();
    let dir_b = new_temp_dir();

    let peer_id_a = write_p2p_identity(&dir_a.join("data/p2p/identity.key"));
    let _peer_id_b = write_p2p_identity(&dir_b.join("data/p2p/identity.key"));

    write_server_config_with_p2p(
        &dir_a.join("config.toml"),
        "127.0.0.1",
        server_a_port,
        "sqlite::memory:",
        "127.0.0.1",
        p2p_a_port,
        "./data/p2p/identity.key",
        &[],
    );

    let bootstrap_addr = format!("/ip4/127.0.0.1/tcp/{p2p_a_port}/p2p/{peer_id_a}");
    let config_b_path = dir_b.join("config.toml");
    write_server_config_with_p2p(
        &config_b_path,
        "127.0.0.1",
        server_b_port,
        "sqlite::memory:",
        "127.0.0.1",
        p2p_b_port,
        "./data/p2p/identity.key",
        &[bootstrap_addr],
    );
    let mut cfg_b = fs::read_to_string(&config_b_path).unwrap();
    cfg_b.push_str("discovery.enabled = false\n");
    fs::write(&config_b_path, cfg_b).unwrap();

    let mut server_a = spawn_server(&dir_a, |_| {});
    let addr_a = format!("127.0.0.1:{server_a_port}");
    wait_for_http_status(&mut server_a.child, &addr_a, "/readyz", 200).await;

    let mut server_b = spawn_server(&dir_b, |_| {});
    let addr_b = format!("127.0.0.1:{server_b_port}");
    wait_for_http_status(&mut server_b.child, &addr_b, "/readyz", 200).await;

    let setup_a = json!({
        "admin_username": "bootstrap-admin",
        "instance_name": "Bootstrap Instance"
    })
    .to_string();
    let res = http_post(&addr_a, "/api/v1/instance/setup", &setup_a).await;
    assert_eq!(response_status(&res), 200);

    let setup_b = json!({
        "admin_username": "private-admin",
        "instance_name": "Private Instance",
        "discovery_enabled": false
    })
    .to_string();
    let res = http_post(&addr_b, "/api/v1/instance/setup", &setup_b).await;
    assert_eq!(response_status(&res), 200);

    let token_a = register_and_authenticate(&addr_a, "bootstrap-admin", [5u8; 32]).await;
    let token_b = register_and_authenticate(&addr_b, "private-admin", [6u8; 32]).await;

    sleep(Duration::from_secs(3)).await;

    let instance_res = http_response(&addr_b, "/api/v1/instance").await;
    assert_eq!(response_status(&instance_res), 200);
    let instance_value: serde_json::Value =
        serde_json::from_str(response_body(&instance_res)).unwrap();
    assert_eq!(instance_value["data"]["discovery_enabled"], json!(false));

    let health_b = http_response_with_bearer(&addr_b, "/api/v1/admin/health", &token_b).await;
    assert_eq!(response_status(&health_b), 200);
    let value_b: serde_json::Value = serde_json::from_str(response_body(&health_b)).unwrap();
    let data_b = value_b.get("data").and_then(|v| v.as_object()).unwrap();
    assert_eq!(data_b.get("p2p_discovery_enabled"), Some(&json!(false)));
    assert_eq!(
        data_b.get("p2p_discovery_label"),
        Some(&json!("Disabled (Unlisted)"))
    );
    assert_eq!(data_b.get("p2p_connection_count"), Some(&json!(0)));
    assert_eq!(data_b.get("p2p_discovered_instances"), Some(&json!(0)));

    let health_a = http_response_with_bearer(&addr_a, "/api/v1/admin/health", &token_a).await;
    assert_eq!(response_status(&health_a), 200);
    let value_a: serde_json::Value = serde_json::from_str(response_body(&health_a)).unwrap();
    let data_a = value_a.get("data").and_then(|v| v.as_object()).unwrap();
    assert_eq!(data_a.get("p2p_discovered_instances"), Some(&json!(0)));
}

#[tokio::test]
async fn p2p_discovery_reenabled_after_restart_resumes_discovery() {
    use serde_json::json;

    let server_a_port = pick_free_port();
    let server_b_port = pick_free_port();
    let p2p_a_port = pick_free_port();
    let p2p_b_port = pick_free_port();

    let dir_a = new_temp_dir();
    let dir_b = new_temp_dir();

    let peer_id_a = write_p2p_identity(&dir_a.join("data/p2p/identity.key"));
    let _peer_id_b = write_p2p_identity(&dir_b.join("data/p2p/identity.key"));

    write_server_config_with_p2p(
        &dir_a.join("config.toml"),
        "127.0.0.1",
        server_a_port,
        "sqlite::memory:",
        "127.0.0.1",
        p2p_a_port,
        "./data/p2p/identity.key",
        &[],
    );

    let bootstrap_addr = format!("/ip4/127.0.0.1/tcp/{p2p_a_port}/p2p/{peer_id_a}");
    let config_b_path = dir_b.join("config.toml");
    write_server_config_with_p2p(
        &config_b_path,
        "127.0.0.1",
        server_b_port,
        "sqlite::memory:",
        "127.0.0.1",
        p2p_b_port,
        "./data/p2p/identity.key",
        &[bootstrap_addr],
    );
    let mut cfg_b = fs::read_to_string(&config_b_path).unwrap();
    cfg_b.push_str("discovery.enabled = false\n");
    fs::write(&config_b_path, cfg_b).unwrap();

    let mut server_a = spawn_server(&dir_a, |_| {});
    let addr_a = format!("127.0.0.1:{server_a_port}");
    wait_for_http_status(&mut server_a.child, &addr_a, "/readyz", 200).await;

    let mut server_b = spawn_server(&dir_b, |_| {});
    let addr_b = format!("127.0.0.1:{server_b_port}");
    wait_for_http_status(&mut server_b.child, &addr_b, "/readyz", 200).await;

    let setup_a = json!({
        "admin_username": "bootstrap-admin",
        "instance_name": "Bootstrap Instance"
    })
    .to_string();
    let res = http_post(&addr_a, "/api/v1/instance/setup", &setup_a).await;
    assert_eq!(response_status(&res), 200);

    let setup_b = json!({
        "admin_username": "private-admin",
        "instance_name": "Private Instance",
        "discovery_enabled": false
    })
    .to_string();
    let res = http_post(&addr_b, "/api/v1/instance/setup", &setup_b).await;
    assert_eq!(response_status(&res), 200);

    let token_b = register_and_authenticate(&addr_b, "private-admin", [7u8; 32]).await;

    sleep(Duration::from_secs(3)).await;

    let health_b = http_response_with_bearer(&addr_b, "/api/v1/admin/health", &token_b).await;
    assert_eq!(response_status(&health_b), 200);
    let value_b: serde_json::Value = serde_json::from_str(response_body(&health_b)).unwrap();
    let data_b = value_b.get("data").and_then(|v| v.as_object()).unwrap();
    assert_eq!(data_b.get("p2p_discovery_enabled"), Some(&json!(false)));
    assert_eq!(data_b.get("p2p_connection_count"), Some(&json!(0)));
    assert_eq!(data_b.get("p2p_discovered_instances"), Some(&json!(0)));

    server_b.child.kill().unwrap();
    let _ = server_b.child.wait();

    let cfg_b = fs::read_to_string(&config_b_path).unwrap();
    let cfg_b = cfg_b.replace("discovery.enabled = false\n", "discovery.enabled = true\n");
    fs::write(&config_b_path, cfg_b).unwrap();

    let mut server_b_restarted = spawn_server(&dir_b, |_| {});
    wait_for_http_status(&mut server_b_restarted.child, &addr_b, "/readyz", 200).await;

    let setup_b_restarted = json!({
        "admin_username": "private-admin-2",
        "instance_name": "Private Instance Reenabled"
    })
    .to_string();
    let res = http_post(&addr_b, "/api/v1/instance/setup", &setup_b_restarted).await;
    assert_eq!(response_status(&res), 200);

    let token_b_restarted = register_and_authenticate(&addr_b, "private-admin-2", [8u8; 32]).await;

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut discovered = false;
    while Instant::now() < deadline {
        let res =
            http_response_with_bearer(&addr_b, "/api/v1/admin/health", &token_b_restarted).await;
        if response_status(&res) == 200 {
            let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
            let data = value.get("data").and_then(|v| v.as_object()).unwrap();
            let discovery_enabled = data
                .get("p2p_discovery_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let connection_count = data
                .get("p2p_connection_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let discovered_instances = data
                .get("p2p_discovered_instances")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if discovery_enabled && connection_count >= 1 && discovered_instances >= 1 {
                discovered = true;
                break;
            }
        }
        sleep(Duration::from_millis(200)).await;
    }

    assert!(
        discovered,
        "expected discovery to resume after re-enabling config and restarting instance"
    );
}

#[tokio::test]
async fn env_vars_override_config_toml() {
    let file_port = pick_free_port();
    let mut env_port = pick_free_port();
    while env_port == file_port {
        env_port = pick_free_port();
    }

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", file_port, None);

    let mut server = spawn_server(&dir, |cmd| {
        cmd.env("DISCOOL_SERVER__PORT", env_port.to_string());
    });

    let addr = format!("127.0.0.1:{env_port}");
    wait_for_bind(&mut server.child, &addr).await;
}

#[tokio::test]
async fn discool_config_overrides_config_toml() {
    let file_port = pick_free_port();
    let mut custom_port = pick_free_port();
    while custom_port == file_port {
        custom_port = pick_free_port();
    }

    let dir = new_temp_dir();
    let custom_path = dir.join("custom.toml");
    write_server_config(&dir.join("config.toml"), "127.0.0.1", file_port, None);
    write_server_config(&custom_path, "127.0.0.1", custom_port, None);

    let mut server = spawn_server(&dir, |cmd| {
        cmd.env("DISCOOL_CONFIG", custom_path.as_os_str());
    });

    let addr = format!("127.0.0.1:{custom_port}");
    wait_for_bind(&mut server.child, &addr).await;
}

#[tokio::test]
async fn env_vars_override_discool_config() {
    let file_port = pick_free_port();
    let mut custom_port = pick_free_port();
    while custom_port == file_port {
        custom_port = pick_free_port();
    }
    let mut env_port = pick_free_port();
    while env_port == file_port || env_port == custom_port {
        env_port = pick_free_port();
    }

    let dir = new_temp_dir();
    let custom_path = dir.join("custom.toml");
    write_server_config(&dir.join("config.toml"), "127.0.0.1", file_port, None);
    write_server_config(&custom_path, "127.0.0.1", custom_port, None);

    let mut server = spawn_server(&dir, |cmd| {
        cmd.env("DISCOOL_CONFIG", custom_path.as_os_str());
        cmd.env("DISCOOL_SERVER__PORT", env_port.to_string());
    });

    let addr = format!("127.0.0.1:{env_port}");
    wait_for_bind(&mut server.child, &addr).await;
}

#[tokio::test]
async fn instance_returns_uninitialized_on_fresh_server() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let res = http_response(&addr, "/api/v1/instance").await;
    assert_eq!(response_status(&res), 200);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value, json!({ "data": { "initialized": false } }));
}

#[tokio::test]
async fn instance_setup_then_get_returns_initialized() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "avatar_color": "#3399ff",
        "instance_name": "My Instance",
        "instance_description": "A cool place to hang out",
        "discovery_enabled": true
    })
    .to_string();

    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({
            "data": {
                "initialized": true,
                "name": "My Instance",
                "description": "A cool place to hang out",
                "discovery_enabled": true,
                "admin": {
                    "username": "tomas",
                    "avatar_color": "#3399ff"
                }
            }
        })
    );

    let res = http_response(&addr, "/api/v1/instance").await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({
            "data": {
                "initialized": true,
                "name": "My Instance",
                "description": "A cool place to hang out",
                "discovery_enabled": true,
                "admin": {
                    "username": "tomas",
                    "avatar_color": "#3399ff"
                }
            }
        })
    );
}

#[tokio::test]
async fn instance_setup_conflicts_on_second_call() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "instance_name": "My Instance"
    })
    .to_string();

    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);

    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 409);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "CONFLICT", "message": "Instance has already been initialized", "details": {} } })
    );
}

#[tokio::test]
async fn instance_setup_returns_409_when_initialized_even_with_invalid_body() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "instance_name": "My Instance"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);

    let res = http_post(&addr, "/api/v1/instance/setup", "{}").await;
    assert_eq!(response_status(&res), 409);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "CONFLICT", "message": "Instance has already been initialized", "details": {} } })
    );
}

#[tokio::test]
async fn instance_setup_returns_422_for_missing_admin_username() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({ "instance_name": "My Instance" }).to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 422);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "VALIDATION_ERROR", "message": "admin_username is required", "details": {} } })
    );
}

#[tokio::test]
async fn instance_setup_returns_422_for_missing_instance_name() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({ "admin_username": "tomas" }).to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 422);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "VALIDATION_ERROR", "message": "instance_name is required", "details": {} } })
    );
}

#[tokio::test]
async fn admin_health_returns_401_before_instance_setup() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let res = http_response(&addr, "/api/v1/admin/health").await;
    assert_eq!(response_status(&res), 401);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "UNAUTHORIZED", "message": "Missing Authorization header", "details": {} } })
    );
}

#[tokio::test]
async fn admin_health_returns_200_after_instance_setup() {
    use ed25519_dalek::Signer;
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "instance_name": "My Instance"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);

    let did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": did_key, "username": "tomas" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap();

    let signing = ed25519_dalek::SigningKey::from_bytes(&[1u8; 32]);
    let sig = signing.sign(challenge.as_bytes()).to_bytes();
    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let token = value["data"]["token"].as_str().unwrap();

    let res = http_response_with_bearer(&addr, "/api/v1/admin/health", token).await;
    assert_eq!(response_status(&res), 200);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let data = value.get("data").and_then(|v| v.as_object()).unwrap();
    assert_eq!(data.get("websocket_connections"), Some(&json!(0)));
    assert_eq!(data.get("p2p_discovered_instances"), Some(&json!(0)));
    assert_eq!(data.get("p2p_connection_count"), Some(&json!(0)));
    assert_eq!(data.get("p2p_message_rate_per_minute"), Some(&json!(0.0)));
    assert_eq!(data.get("p2p_rejected_total"), Some(&json!(0)));
    assert_eq!(data.get("p2p_throttled_total"), Some(&json!(0)));
    assert_eq!(data.get("p2p_discovery_enabled"), Some(&json!(true)));
    assert_eq!(data.get("p2p_discovery_label"), Some(&json!("Enabled")));
    assert!(data.get("uptime_seconds").is_some());
    assert!(data.get("db_pool_max").is_some());
}

#[tokio::test]
async fn admin_health_reports_discovery_disabled_when_p2p_runtime_disabled() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    let cfg_path = dir.join("config.toml");
    write_server_config(&cfg_path, "127.0.0.1", port, None);

    let mut cfg = fs::read_to_string(&cfg_path).unwrap();
    cfg.push_str("\n[p2p]\nenabled = false\ndiscovery.enabled = true\n");
    fs::write(&cfg_path, cfg).unwrap();

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "instance_name": "My Instance"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);

    let token = register_and_authenticate(&addr, "tomas", [11u8; 32]).await;
    let res = http_response_with_bearer(&addr, "/api/v1/admin/health", &token).await;
    assert_eq!(response_status(&res), 200);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let data = value.get("data").and_then(|v| v.as_object()).unwrap();
    assert_eq!(data.get("p2p_discovery_enabled"), Some(&json!(false)));
    assert_eq!(
        data.get("p2p_discovery_label"),
        Some(&json!("Disabled (Unlisted)"))
    );
}

#[tokio::test]
async fn admin_health_returns_403_for_non_admin_user() {
    use ed25519_dalek::Signer;
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "instance_name": "My Instance"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);

    // Register admin user.
    let admin_did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": admin_did_key, "username": "tomas" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    // Register non-admin user (same instance).
    let did_key = did_for_signing_key([2u8; 32]);
    let register = json!({ "did_key": did_key, "username": "liam" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    // Authenticate non-admin user.
    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap();

    let signing = ed25519_dalek::SigningKey::from_bytes(&[2u8; 32]);
    let sig = signing.sign(challenge.as_bytes()).to_bytes();
    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let token = value["data"]["token"].as_str().unwrap();

    // Non-admin should get 403 Forbidden.
    let res = http_response_with_bearer(&addr, "/api/v1/admin/health", token).await;
    assert_eq!(response_status(&res), 403);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "FORBIDDEN", "message": "Admin access required", "details": {} } })
    );
}

#[tokio::test]
async fn admin_backup_returns_401_when_missing_auth() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let res = http_post(&addr, "/api/v1/admin/backup", "").await;
    assert_eq!(response_status(&res), 401);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "UNAUTHORIZED", "message": "Missing Authorization header", "details": {} } })
    );
}

#[tokio::test]
async fn admin_backup_returns_200_and_sqlite_magic_bytes_after_instance_setup() {
    use ed25519_dalek::Signer;
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "instance_name": "My Instance"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);

    let did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": did_key, "username": "tomas" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap().to_string();

    let signing = ed25519_dalek::SigningKey::from_bytes(&[1u8; 32]);
    let sig = signing.sign(challenge.as_bytes()).to_bytes();
    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let token = value["data"]["token"].as_str().unwrap();

    let res = http_post_bytes_with_bearer(&addr, "/api/v1/admin/backup", "", token).await;
    let (header, body) = response_header_and_body_bytes(&res);
    assert_eq!(response_status(&header), 200);

    let content_type = response_header(&header, "content-type").unwrap_or_default();
    assert!(
        content_type.starts_with("application/octet-stream"),
        "unexpected content-type: {content_type}"
    );

    let cache_control = response_header(&header, "cache-control").unwrap_or_default();
    assert_eq!(cache_control, "no-store");

    let content_disposition = response_header(&header, "content-disposition").unwrap_or_default();
    assert!(
        content_disposition.contains("attachment"),
        "unexpected content-disposition: {content_disposition}"
    );
    assert!(
        content_disposition.contains(".db"),
        "expected .db filename; content-disposition: {content_disposition}"
    );

    assert!(
        body.starts_with(b"SQLite format 3\0"),
        "expected sqlite magic bytes at start"
    );
}

#[tokio::test]
async fn auth_register_returns_201_with_expected_json() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let did_key = did_for_signing_key([1u8; 32]);
    let req = json!({
        "did_key": did_key,
        "username": "liam",
        "avatar_color": "#3B82F6"
    })
    .to_string();

    let res = http_post(&addr, "/api/v1/auth/register", &req).await;
    assert_eq!(response_status(&res), 201);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"]["username"], json!("liam"));
    assert_eq!(value["data"]["avatar_color"], json!("#3B82F6"));
    assert!(value["data"]["id"].as_str().is_some());
    assert!(value["data"]["created_at"].as_str().is_some());
}

#[tokio::test]
async fn auth_register_returns_409_for_duplicate_did() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let did_key = did_for_signing_key([1u8; 32]);
    let req1 = json!({ "did_key": did_key, "username": "liam" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &req1).await;
    assert_eq!(response_status(&res), 201);

    let req2 =
        json!({ "did_key": did_for_signing_key([1u8; 32]), "username": "other" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &req2).await;
    assert_eq!(response_status(&res), 409);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "CONFLICT", "message": "Identity already registered on this instance", "details": {} } })
    );
}

#[tokio::test]
async fn auth_register_returns_409_for_duplicate_username() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let req1 = json!({
        "did_key": did_for_signing_key([1u8; 32]),
        "username": "liam"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &req1).await;
    assert_eq!(response_status(&res), 201);

    let req2 = json!({
        "did_key": did_for_signing_key([2u8; 32]),
        "username": "liam"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &req2).await;
    assert_eq!(response_status(&res), 409);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "CONFLICT", "message": "Username already taken", "details": {} } })
    );
}

#[tokio::test]
async fn auth_register_returns_422_for_invalid_did_format() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let req = json!({ "did_key": "nope", "username": "liam" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &req).await;
    assert_eq!(response_status(&res), 422);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "VALIDATION_ERROR", "message": "Invalid DID format: must start with did:key:z6Mk", "details": {} } })
    );
}

#[tokio::test]
async fn auth_register_returns_422_for_empty_username() {
    use serde_json::json;

    let port = pick_free_port();

    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let req = json!({
        "did_key": did_for_signing_key([1u8; 32]),
        "username": "   "
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &req).await;
    assert_eq!(response_status(&res), 422);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "VALIDATION_ERROR", "message": "username is required", "details": {} } })
    );
}

#[tokio::test]
async fn auth_challenge_returns_200_for_registered_did() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": did_key, "username": "tomas" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap_or("");
    assert_eq!(challenge.len(), 64);
    assert!(challenge.chars().all(|c| c.is_ascii_hexdigit()));
}

#[tokio::test]
async fn auth_challenge_returns_404_for_unregistered_did() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let challenge_req = json!({ "did_key": did_for_signing_key([1u8; 32]) }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 404);
}

#[tokio::test]
async fn auth_verify_returns_200_for_valid_signature() {
    use ed25519_dalek::Signer;
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": did_key, "username": "tomas" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap();

    let signing = ed25519_dalek::SigningKey::from_bytes(&[1u8; 32]);
    let sig = signing.sign(challenge.as_bytes()).to_bytes();

    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 200);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert!(value["data"]["token"].as_str().is_some());
    assert!(value["data"]["expires_at"].as_str().is_some());
    assert!(value["data"]["user"]["id"].as_str().is_some());
}

#[tokio::test]
async fn auth_verify_returns_401_for_invalid_signature() {
    use ed25519_dalek::Signer;
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": did_key, "username": "liam" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap();

    let signing = ed25519_dalek::SigningKey::from_bytes(&[2u8; 32]); // wrong key
    let sig = signing.sign(challenge.as_bytes()).to_bytes();

    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn auth_verify_returns_401_for_expired_challenge() {
    use ed25519_dalek::Signer;
    use serde_json::json;
    use std::io::Write;

    let port = pick_free_port();
    let dir = new_temp_dir();

    // Override the challenge TTL to make expiry test fast.
    let cfg_path = dir.join("config.toml");
    write_server_config(&cfg_path, "127.0.0.1", port, None);
    let mut f = fs::OpenOptions::new().append(true).open(&cfg_path).unwrap();
    f.write_all(b"\n[auth]\nchallenge_ttl_seconds = 1\n")
        .unwrap();

    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": did_key, "username": "liam" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap();

    sleep(Duration::from_secs(2)).await;

    let signing = ed25519_dalek::SigningKey::from_bytes(&[1u8; 32]);
    let sig = signing.sign(challenge.as_bytes()).to_bytes();

    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn auth_verify_rejects_replay() {
    use ed25519_dalek::Signer;
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": did_key, "username": "liam" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap();

    let signing = ed25519_dalek::SigningKey::from_bytes(&[1u8; 32]);
    let sig = signing.sign(challenge.as_bytes()).to_bytes();
    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();

    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 200);

    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn auth_logout_invalidates_token_for_protected_routes() {
    use ed25519_dalek::Signer;
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "instance_name": "My Instance"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);

    let did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": did_key, "username": "tomas" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap();

    let signing = ed25519_dalek::SigningKey::from_bytes(&[1u8; 32]);
    let sig = signing.sign(challenge.as_bytes()).to_bytes();
    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let token = value["data"]["token"].as_str().unwrap();

    let res = http_response_with_bearer(&addr, "/api/v1/admin/health", token).await;
    assert_eq!(response_status(&res), 200);

    let res = http_delete_with_bearer(&addr, "/api/v1/auth/logout", token).await;
    assert_eq!(response_status(&res), 204);

    let res = http_response_with_bearer(&addr, "/api/v1/admin/health", token).await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn expired_session_returns_401() {
    use ed25519_dalek::Signer;
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();

    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );

    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let setup = json!({
        "admin_username": "tomas",
        "instance_name": "My Instance"
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/instance/setup", &setup).await;
    assert_eq!(response_status(&res), 200);

    let did_key = did_for_signing_key([1u8; 32]);
    let register = json!({ "did_key": did_key, "username": "tomas" }).to_string();
    let res = http_post(&addr, "/api/v1/auth/register", &register).await;
    assert_eq!(response_status(&res), 201);

    let challenge_req = json!({ "did_key": did_key }).to_string();
    let res = http_post(&addr, "/api/v1/auth/challenge", &challenge_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let challenge = value["data"]["challenge"].as_str().unwrap();

    let signing = ed25519_dalek::SigningKey::from_bytes(&[1u8; 32]);
    let sig = signing.sign(challenge.as_bytes()).to_bytes();
    let verify_req = json!({
        "did_key": did_key,
        "challenge": challenge,
        "signature": bytes_to_hex(&sig),
    })
    .to_string();
    let res = http_post(&addr, "/api/v1/auth/verify", &verify_req).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let token = value["data"]["token"].as_str().unwrap();

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    sqlx::query("UPDATE sessions SET expires_at = ?1 WHERE token = ?2")
        .bind("2000-01-01T00:00:00Z")
        .bind(token)
        .execute(&pool)
        .await
        .unwrap();
    drop(pool);

    let res = http_response_with_bearer(&addr, "/api/v1/admin/health", token).await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn guilds_require_authentication() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let create_body = json!({ "name": "Makers Hub" }).to_string();
    let res = http_post(&addr, "/api/v1/guilds", &create_body).await;
    assert_eq!(response_status(&res), 401);

    let res = http_response(&addr, "/api/v1/guilds").await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn guilds_create_sets_owner_and_default_general_channel() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "liam", [21u8; 32]).await;
    let create_body = json!({
        "name": "Makers Hub",
        "description": "Build cool things",
    })
    .to_string();

    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &create_body, &token).await;
    assert_eq!(response_status(&res), 201);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"]["name"], json!("Makers Hub"));
    assert_eq!(value["data"]["slug"], json!("makers-hub"));
    assert_eq!(value["data"]["default_channel_slug"], json!("general"));
    assert_eq!(value["data"]["is_owner"], json!(true));

    let res = http_response_with_bearer(&addr, "/api/v1/guilds", &token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"].as_array().unwrap().len(), 1);
    assert_eq!(value["data"][0]["slug"], json!("makers-hub"));
}

#[tokio::test]
async fn guilds_update_rejects_non_owner_and_allows_owner() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner", [31u8; 32]).await;
    let create_body = json!({ "name": "Owner Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &create_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let created: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let slug = created["data"]["slug"].as_str().unwrap();

    let other_token = register_and_authenticate(&addr, "other", [32u8; 32]).await;
    let patch_body = json!({ "name": "Attempted Takeover" }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{slug}"),
        &patch_body,
        &other_token,
    )
    .await;
    assert_eq!(response_status(&res), 403);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["error"]["code"], json!("FORBIDDEN"));

    let owner_patch = json!({
        "name": "Owner Guild Updated",
        "description": "Updated by owner",
    })
    .to_string();
    let res = http_patch_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{slug}"),
        &owner_patch,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);
    let updated: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(updated["data"]["name"], json!("Owner Guild Updated"));
    assert_eq!(updated["data"]["description"], json!("Updated by owner"));
}

#[tokio::test]
async fn channels_mutations_require_authentication() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let create_body = json!({ "name": "Ops", "channel_type": "text" }).to_string();
    let res = http_post(&addr, "/api/v1/guilds/lobby/channels", &create_body).await;
    assert_eq!(response_status(&res), 401);

    let reorder_body = json!({ "channel_slugs": ["general"] }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        "/api/v1/guilds/lobby/channels/reorder",
        &reorder_body,
        "bad-token",
    )
    .await;
    assert_eq!(response_status(&res), 401);

    let res =
        http_delete_with_bearer(&addr, "/api/v1/guilds/lobby/channels/general", "bad-token").await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn channels_owner_crud_reorder_and_default_fallback_work() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "owner", [41u8; 32]).await;
    let guild_body = json!({ "name": "Owner Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();

    let list_path = format!("/api/v1/guilds/{guild_slug}/channels");
    let res = http_response_with_bearer(&addr, &list_path, &token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"].as_array().unwrap().len(), 1);
    assert_eq!(value["data"][0]["slug"], json!("general"));
    assert_eq!(value["data"][0]["channel_type"], json!("text"));

    let create_voice = json!({
        "name": "Standup Voice",
        "channel_type": "voice",
    })
    .to_string();
    let res = http_post_with_bearer(&addr, &list_path, &create_voice, &token).await;
    assert_eq!(response_status(&res), 201);
    let created_voice: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let voice_slug = created_voice["data"]["slug"].as_str().unwrap().to_string();

    let create_text = json!({
        "name": "Announcements",
        "channel_type": "text",
    })
    .to_string();
    let res = http_post_with_bearer(&addr, &list_path, &create_text, &token).await;
    assert_eq!(response_status(&res), 201);
    let created_text: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let text_slug = created_text["data"]["slug"].as_str().unwrap().to_string();

    let rename_body = json!({ "name": "Release Notes" }).to_string();
    let rename_path = format!("/api/v1/guilds/{guild_slug}/channels/{text_slug}");
    let res = http_patch_with_bearer(&addr, &rename_path, &rename_body, &token).await;
    assert_eq!(response_status(&res), 200);
    let renamed: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let renamed_slug = renamed["data"]["slug"].as_str().unwrap().to_string();

    let reorder_body = json!({
        "channel_slugs": [voice_slug, renamed_slug, "general"],
    })
    .to_string();
    let reorder_path = format!("/api/v1/guilds/{guild_slug}/channels/reorder");
    let res = http_patch_with_bearer(&addr, &reorder_path, &reorder_body, &token).await;
    assert_eq!(response_status(&res), 200);
    let reordered: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(reordered["data"][0]["channel_type"], json!("voice"));
    assert_eq!(reordered["data"][0]["position"], json!(0));
    assert_eq!(reordered["data"][1]["slug"], json!(renamed_slug));
    assert_eq!(reordered["data"][2]["slug"], json!("general"));

    let delete_voice_path = format!("/api/v1/guilds/{guild_slug}/channels/{voice_slug}");
    let res = http_delete_with_bearer(&addr, &delete_voice_path, &token).await;
    assert_eq!(response_status(&res), 200);
    let deleted_voice: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(deleted_voice["data"]["deleted_slug"], json!(voice_slug));
    assert_eq!(
        deleted_voice["data"]["fallback_channel_slug"],
        json!("general")
    );

    let delete_general_path = format!("/api/v1/guilds/{guild_slug}/channels/general");
    let res = http_delete_with_bearer(&addr, &delete_general_path, &token).await;
    assert_eq!(response_status(&res), 200);
    let deleted_general: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(deleted_general["data"]["deleted_slug"], json!("general"));
    assert_eq!(
        deleted_general["data"]["fallback_channel_slug"],
        json!(renamed_slug)
    );

    let res = http_response_with_bearer(&addr, &list_path, &token).await;
    assert_eq!(response_status(&res), 200);
    let listed: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(listed["data"].as_array().unwrap().len(), 1);
    assert_eq!(listed["data"][0]["slug"], json!(renamed_slug));
    assert_eq!(listed["data"][0]["is_default"], json!(true));

    let delete_last_path = format!("/api/v1/guilds/{guild_slug}/channels/{renamed_slug}");
    let res = http_delete_with_bearer(&addr, &delete_last_path, &token).await;
    assert_eq!(response_status(&res), 422);
}

#[tokio::test]
async fn channels_mutations_reject_non_owner() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner", [51u8; 32]).await;
    let other_token = register_and_authenticate(&addr, "other", [52u8; 32]).await;
    let guild_body = json!({ "name": "Owner Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();

    let create_path = format!("/api/v1/guilds/{guild_slug}/channels");
    let create_body = json!({ "name": "Ops", "channel_type": "text" }).to_string();
    let res = http_post_with_bearer(&addr, &create_path, &create_body, &other_token).await;
    assert_eq!(response_status(&res), 403);
    let forbidden: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(forbidden["error"]["code"], json!("FORBIDDEN"));

    let update_path = format!("/api/v1/guilds/{guild_slug}/channels/general");
    let update_body = json!({ "name": "General Updated" }).to_string();
    let res = http_patch_with_bearer(&addr, &update_path, &update_body, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let reorder_path = format!("/api/v1/guilds/{guild_slug}/channels/reorder");
    let reorder_body = json!({ "channel_slugs": ["general"] }).to_string();
    let res = http_patch_with_bearer(&addr, &reorder_path, &reorder_body, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let delete_path = format!("/api/v1/guilds/{guild_slug}/channels/general");
    let res = http_delete_with_bearer(&addr, &delete_path, &other_token).await;
    assert_eq!(response_status(&res), 403);
}

#[tokio::test]
async fn channel_permission_overrides_private_visibility_and_cache_invalidation() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-overrides", [81u8; 32]).await;
    let manager_token = register_and_authenticate(&addr, "manager-overrides", [82u8; 32]).await;
    let viewer_token = register_and_authenticate(&addr, "viewer-overrides", [83u8; 32]).await;

    let guild_body = json!({ "name": "Overrides Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild["data"]["id"].as_str().unwrap().to_string();
    let channels_path = format!("/api/v1/guilds/{guild_slug}/channels");
    let roles_path = format!("/api/v1/guilds/{guild_slug}/roles");

    let create_role_body = json!({ "name": "Channel Manager", "color": "#3366ff" }).to_string();
    let res = http_post_with_bearer(&addr, &roles_path, &create_role_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let manager_role: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let manager_role_id = manager_role["data"]["id"].as_str().unwrap().to_string();

    let update_role_path = format!("/api/v1/guilds/{guild_slug}/roles/{manager_role_id}");
    let update_role_body = json!({ "permissions_bitflag": 2 }).to_string();
    let res =
        http_patch_with_bearer(&addr, &update_role_path, &update_role_body, &owner_token).await;
    assert_eq!(response_status(&res), 200);

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let manager_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("manager-overrides")
        .fetch_one(&pool)
        .await
        .unwrap();
    let viewer_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("viewer-overrides")
        .fetch_one(&pool)
        .await
        .unwrap();

    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code) VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&manager_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code) VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&viewer_id)
    .bind("2026-02-28T00:00:01Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO role_assignments (guild_id, user_id, role_id, assigned_at) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(&guild_id)
    .bind(&manager_id)
    .bind(&manager_role_id)
    .bind("2026-02-28T00:00:02Z")
    .execute(&pool)
    .await
    .unwrap();
    drop(pool);

    let create_secret_body = json!({ "name": "Secret", "channel_type": "text" }).to_string();
    let res =
        http_post_with_bearer(&addr, &channels_path, &create_secret_body, &manager_token).await;
    assert_eq!(response_status(&res), 201);
    let secret_channel: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let secret_slug = secret_channel["data"]["slug"].as_str().unwrap().to_string();

    let overrides_path =
        format!("/api/v1/guilds/{guild_slug}/channels/{secret_slug}/permission-overrides");
    let manager_override_path = format!("{overrides_path}/{manager_role_id}");

    let res = http_response(&addr, &overrides_path).await;
    assert_eq!(response_status(&res), 401);

    let bad_token_body = json!({ "allow_bitflag": 0, "deny_bitflag": 0 }).to_string();
    let res =
        http_put_with_bearer(&addr, &manager_override_path, &bad_token_body, "bad-token").await;
    assert_eq!(response_status(&res), 401);

    let res = http_response_with_bearer(&addr, &overrides_path, &viewer_token).await;
    assert_eq!(response_status(&res), 403);

    let res = http_response_with_bearer(&addr, &roles_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let roles_value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let everyone_role_id = roles_value["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["is_default"] == json!(true))
        .and_then(|item| item["id"].as_str())
        .unwrap()
        .to_string();

    let overlap_body = json!({ "allow_bitflag": 4096, "deny_bitflag": 4096 }).to_string();
    let res =
        http_put_with_bearer(&addr, &manager_override_path, &overlap_body, &owner_token).await;
    assert_eq!(response_status(&res), 422);

    let unknown_role_path = format!("{overrides_path}/unknown-role");
    let valid_body = json!({ "allow_bitflag": 0, "deny_bitflag": 4096 }).to_string();
    let res = http_put_with_bearer(&addr, &unknown_role_path, &valid_body, &owner_token).await;
    assert_eq!(response_status(&res), 422);

    let everyone_override_path = format!("{overrides_path}/{everyone_role_id}");
    let deny_view_body = json!({ "allow_bitflag": 0, "deny_bitflag": 4096 }).to_string();
    let res = http_put_with_bearer(
        &addr,
        &everyone_override_path,
        &deny_view_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);

    let res = http_response_with_bearer(&addr, &overrides_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let listed_overrides: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let everyone_override = listed_overrides["data"]["overrides"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["role_id"] == json!(everyone_role_id))
        .unwrap();
    assert_eq!(everyone_override["deny_bitflag"], json!(4096));

    let res = http_response_with_bearer(&addr, &channels_path, &viewer_token).await;
    assert_eq!(response_status(&res), 200);
    let viewer_channels: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let viewer_slugs: Vec<&str> = viewer_channels["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["slug"].as_str())
        .collect();
    assert!(!viewer_slugs.contains(&secret_slug.as_str()));

    let allow_manager_view_body = json!({ "allow_bitflag": 4096, "deny_bitflag": 0 }).to_string();
    let res = http_put_with_bearer(
        &addr,
        &manager_override_path,
        &allow_manager_view_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);

    let res = http_response_with_bearer(&addr, &channels_path, &manager_token).await;
    assert_eq!(response_status(&res), 200);
    let manager_channels: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let manager_slugs: Vec<&str> = manager_channels["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["slug"].as_str())
        .collect();
    assert!(manager_slugs.contains(&secret_slug.as_str()));

    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    sqlx::query("UPDATE roles SET permissions_bitflag = 0 WHERE id = ?1")
        .bind(&manager_role_id)
        .execute(&pool)
        .await
        .unwrap();
    drop(pool);

    let stale_create_body =
        json!({ "name": "Cache Before Flush", "channel_type": "text" }).to_string();
    let res =
        http_post_with_bearer(&addr, &channels_path, &stale_create_body, &manager_token).await;
    assert_eq!(response_status(&res), 201);

    let res = http_delete_with_bearer(&addr, &manager_override_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);

    let after_flush_body =
        json!({ "name": "Cache After Flush", "channel_type": "text" }).to_string();
    let res = http_post_with_bearer(&addr, &channels_path, &after_flush_body, &manager_token).await;
    assert_eq!(response_status(&res), 403);
}

#[tokio::test]
async fn categories_mutations_require_authentication() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let create_body = json!({ "name": "Ops" }).to_string();
    let res = http_post(&addr, "/api/v1/guilds/lobby/categories", &create_body).await;
    assert_eq!(response_status(&res), 401);

    let collapse_body = json!({ "collapsed": true }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        "/api/v1/guilds/lobby/categories/ops/collapse",
        &collapse_body,
        "bad-token",
    )
    .await;
    assert_eq!(response_status(&res), 401);

    let res =
        http_delete_with_bearer(&addr, "/api/v1/guilds/lobby/categories/ops", "bad-token").await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn categories_owner_crud_collapse_and_delete_move_channels_to_uncategorized() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "owner-categories", [53u8; 32]).await;
    let guild_body = json!({ "name": "Category Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();

    let categories_path = format!("/api/v1/guilds/{guild_slug}/categories");
    let create_category = json!({ "name": "Ops" }).to_string();
    let res = http_post_with_bearer(&addr, &categories_path, &create_category, &token).await;
    assert_eq!(response_status(&res), 201);
    let category: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(category["data"]["slug"], json!("ops"));
    assert_eq!(category["data"]["collapsed"], json!(false));

    let list_channels_path = format!("/api/v1/guilds/{guild_slug}/channels");
    let create_channel = json!({ "name": "Incidents", "channel_type": "text" }).to_string();
    let res = http_post_with_bearer(&addr, &list_channels_path, &create_channel, &token).await;
    assert_eq!(response_status(&res), 201);
    let created_channel: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let incidents_slug = created_channel["data"]["slug"].as_str().unwrap();

    let reorder_body = json!({
        "channel_positions": [
            { "channel_slug": "general", "category_slug": null, "position": 0 },
            { "channel_slug": incidents_slug, "category_slug": "ops", "position": 0 }
        ]
    })
    .to_string();
    let reorder_path = format!("/api/v1/guilds/{guild_slug}/channels/reorder");
    let res = http_patch_with_bearer(&addr, &reorder_path, &reorder_body, &token).await;
    assert_eq!(response_status(&res), 200);
    let reordered: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let incidents = reordered["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["slug"] == json!(incidents_slug))
        .unwrap();
    assert_eq!(incidents["category_slug"], json!("ops"));
    assert_eq!(incidents["position"], json!(0));

    let reorder_by_slug_body = json!({
        "channel_slugs": [incidents_slug, "general"]
    })
    .to_string();
    let res = http_patch_with_bearer(&addr, &reorder_path, &reorder_by_slug_body, &token).await;
    assert_eq!(response_status(&res), 200);
    let reordered_by_slug: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let incidents_after_slug_reorder = reordered_by_slug["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["slug"] == json!(incidents_slug))
        .unwrap();
    assert_eq!(incidents_after_slug_reorder["category_slug"], json!("ops"));
    assert_eq!(incidents_after_slug_reorder["position"], json!(0));
    let general_after_slug_reorder = reordered_by_slug["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["slug"] == json!("general"))
        .unwrap();
    assert_eq!(
        general_after_slug_reorder["category_slug"],
        serde_json::Value::Null
    );
    assert_eq!(general_after_slug_reorder["position"], json!(0));

    let collapse_path = format!("/api/v1/guilds/{guild_slug}/categories/ops/collapse");
    let collapse_body = json!({ "collapsed": true }).to_string();
    let res = http_patch_with_bearer(&addr, &collapse_path, &collapse_body, &token).await;
    assert_eq!(response_status(&res), 200);
    let collapsed: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(collapsed["data"]["collapsed"], json!(true));

    let res = http_response_with_bearer(&addr, &categories_path, &token).await;
    assert_eq!(response_status(&res), 200);
    let listed_categories: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(listed_categories["data"][0]["collapsed"], json!(true));

    let rename_path = format!("/api/v1/guilds/{guild_slug}/categories/ops");
    let rename_body = json!({ "name": "Operations" }).to_string();
    let res = http_patch_with_bearer(&addr, &rename_path, &rename_body, &token).await;
    assert_eq!(response_status(&res), 200);
    let renamed: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(renamed["data"]["slug"], json!("operations"));

    let delete_path = format!("/api/v1/guilds/{guild_slug}/categories/operations");
    let res = http_delete_with_bearer(&addr, &delete_path, &token).await;
    assert_eq!(response_status(&res), 200);
    let deleted: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(deleted["data"]["deleted_slug"], json!("operations"));
    assert_eq!(deleted["data"]["reassigned_channel_count"], json!(1));

    let res = http_response_with_bearer(&addr, &list_channels_path, &token).await;
    assert_eq!(response_status(&res), 200);
    let listed_channels: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let incidents = listed_channels["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["slug"] == json!(incidents_slug))
        .unwrap();
    assert_eq!(incidents["category_slug"], serde_json::Value::Null);
}

#[tokio::test]
async fn categories_mutations_reject_non_owner() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-categories", [54u8; 32]).await;
    let other_token = register_and_authenticate(&addr, "other-categories", [55u8; 32]).await;
    let guild_body = json!({ "name": "Category Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();

    let categories_path = format!("/api/v1/guilds/{guild_slug}/categories");
    let create_category = json!({ "name": "Ops" }).to_string();
    let res = http_post_with_bearer(&addr, &categories_path, &create_category, &owner_token).await;
    assert_eq!(response_status(&res), 201);

    let create_other = json!({ "name": "Product" }).to_string();
    let res = http_post_with_bearer(&addr, &categories_path, &create_other, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let rename_path = format!("/api/v1/guilds/{guild_slug}/categories/ops");
    let rename_body = json!({ "name": "Operations" }).to_string();
    let res = http_patch_with_bearer(&addr, &rename_path, &rename_body, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let reorder_path = format!("/api/v1/guilds/{guild_slug}/categories/reorder");
    let reorder_body = json!({ "category_slugs": ["ops"] }).to_string();
    let res = http_patch_with_bearer(&addr, &reorder_path, &reorder_body, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let collapse_path = format!("/api/v1/guilds/{guild_slug}/categories/ops/collapse");
    let collapse_body = json!({ "collapsed": true }).to_string();
    let res = http_patch_with_bearer(&addr, &collapse_path, &collapse_body, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let delete_path = format!("/api/v1/guilds/{guild_slug}/categories/ops");
    let res = http_delete_with_bearer(&addr, &delete_path, &other_token).await;
    assert_eq!(response_status(&res), 403);
}

#[tokio::test]
async fn roles_mutations_require_authentication() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let create_body = json!({ "name": "Moderators", "color": "#3366ff" }).to_string();
    let res = http_post(&addr, "/api/v1/guilds/lobby/roles", &create_body).await;
    assert_eq!(response_status(&res), 401);

    let update_body = json!({ "name": "Moderation", "color": "#6633ff" }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        "/api/v1/guilds/lobby/roles/example-role",
        &update_body,
        "bad-token",
    )
    .await;
    assert_eq!(response_status(&res), 401);

    let res = http_delete_with_bearer(
        &addr,
        "/api/v1/guilds/lobby/roles/example-role",
        "bad-token",
    )
    .await;
    assert_eq!(response_status(&res), 401);

    let reorder_body = json!({ "role_ids": ["example-role"] }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        "/api/v1/guilds/lobby/roles/reorder",
        &reorder_body,
        "bad-token",
    )
    .await;
    assert_eq!(response_status(&res), 401);

    let res = http_response(&addr, "/api/v1/guilds/lobby/members").await;
    assert_eq!(response_status(&res), 401);

    let res = websocket_upgrade_response(&addr, "/ws", None).await;
    assert_eq!(response_status(&res), 401);

    let res = websocket_upgrade_response(&addr, "/ws?token=bad-token", None).await;
    assert_eq!(response_status(&res), 401);

    let update_member_roles_body = json!({ "role_ids": ["example-role"] }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        "/api/v1/guilds/lobby/members/example-user/roles",
        &update_member_roles_body,
        "bad-token",
    )
    .await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn roles_mutations_reject_non_owner() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-roles", [56u8; 32]).await;
    let other_token = register_and_authenticate(&addr, "other-roles", [57u8; 32]).await;
    let guild_body = json!({ "name": "Role Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();

    let roles_path = format!("/api/v1/guilds/{guild_slug}/roles");
    let create_role = json!({ "name": "Moderators", "color": "#3366ff" }).to_string();
    let res = http_post_with_bearer(&addr, &roles_path, &create_role, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let created_role: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let role_id = created_role["data"]["id"].as_str().unwrap();

    let create_other = json!({ "name": "Ops", "color": "#112233" }).to_string();
    let res = http_post_with_bearer(&addr, &roles_path, &create_other, &other_token).await;
    assert_eq!(response_status(&res), 403);
    let forbidden: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(forbidden["error"]["code"], json!("FORBIDDEN"));

    let update_path = format!("/api/v1/guilds/{guild_slug}/roles/{role_id}");
    let update_role = json!({ "name": "Ops Team", "color": "#445566" }).to_string();
    let res = http_patch_with_bearer(&addr, &update_path, &update_role, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let delete_path = format!("/api/v1/guilds/{guild_slug}/roles/{role_id}");
    let res = http_delete_with_bearer(&addr, &delete_path, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let reorder_body = json!({ "role_ids": [role_id] }).to_string();
    let reorder_path = format!("/api/v1/guilds/{guild_slug}/roles/reorder");
    let res = http_patch_with_bearer(&addr, &reorder_path, &reorder_body, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let members_path = format!("/api/v1/guilds/{guild_slug}/members");
    let res = http_response_with_bearer(&addr, &members_path, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let update_member_roles_path = format!("/api/v1/guilds/{guild_slug}/members/{role_id}/roles");
    let update_member_roles_body = json!({ "role_ids": [role_id] }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &update_member_roles_path,
        &update_member_roles_body,
        &other_token,
    )
    .await;
    assert_eq!(response_status(&res), 403);
}

#[tokio::test]
async fn roles_owner_crud_hierarchy_and_delete_cleanup_work() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-role-crud", [58u8; 32]).await;
    let _member_token = register_and_authenticate(&addr, "member-role-crud", [59u8; 32]).await;
    let guild_body = json!({ "name": "Owner Role Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();
    let guild_id = guild["data"]["id"].as_str().unwrap();

    let roles_path = format!("/api/v1/guilds/{guild_slug}/roles");
    let res = http_response_with_bearer(&addr, &roles_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let listed: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let listed_roles = listed["data"].as_array().unwrap();
    assert_eq!(listed_roles[0]["name"], json!("Owner"));
    assert_eq!(listed_roles[0]["is_system"], json!(true));
    assert_eq!(listed_roles[0]["permissions_bitflag"], json!(8191));
    let owner_role_id = listed_roles[0]["id"].as_str().unwrap().to_string();
    assert_eq!(listed_roles.last().unwrap()["name"], json!("@everyone"));
    assert_eq!(listed_roles.last().unwrap()["is_default"], json!(true));
    assert_eq!(
        listed_roles.last().unwrap()["permissions_bitflag"],
        json!(5633)
    );
    let everyone_role_id = listed_roles.last().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let create_body = json!({ "name": "Moderators", "color": "#3366ff" }).to_string();
    let res = http_post_with_bearer(&addr, &roles_path, &create_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let created: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let custom_role_id = created["data"]["id"].as_str().unwrap().to_string();
    assert_eq!(created["data"]["name"], json!("Moderators"));

    let create_second_body = json!({ "name": "Helpers", "color": "#22aa88" }).to_string();
    let res = http_post_with_bearer(&addr, &roles_path, &create_second_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let created_second: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let second_custom_role_id = created_second["data"]["id"].as_str().unwrap().to_string();

    let reorder_path = format!("/api/v1/guilds/{guild_slug}/roles/reorder");
    let missing_role_body = json!({ "role_ids": [custom_role_id.clone()] }).to_string();
    let res = http_patch_with_bearer(&addr, &reorder_path, &missing_role_body, &owner_token).await;
    assert_eq!(response_status(&res), 422);

    let duplicate_roles_body =
        json!({ "role_ids": [custom_role_id.clone(), custom_role_id.clone()] }).to_string();
    let res =
        http_patch_with_bearer(&addr, &reorder_path, &duplicate_roles_body, &owner_token).await;
    assert_eq!(response_status(&res), 422);

    let unknown_role_body =
        json!({ "role_ids": [custom_role_id.clone(), "unknown-role-id"] }).to_string();
    let res = http_patch_with_bearer(&addr, &reorder_path, &unknown_role_body, &owner_token).await;
    assert_eq!(response_status(&res), 422);

    let reorder_body = json!({
        "role_ids": [second_custom_role_id.clone(), custom_role_id.clone()],
    })
    .to_string();
    let res = http_patch_with_bearer(&addr, &reorder_path, &reorder_body, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let reordered: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let reordered_roles = reordered["data"].as_array().unwrap();
    assert_eq!(reordered_roles[0]["name"], json!("Owner"));
    assert_eq!(reordered_roles[0]["position"], json!(-1));
    assert_eq!(reordered_roles[1]["id"], json!(second_custom_role_id));
    assert_eq!(reordered_roles[1]["position"], json!(0));
    assert_eq!(reordered_roles[2]["id"], json!(custom_role_id));
    assert_eq!(reordered_roles[2]["position"], json!(1));
    assert_eq!(reordered_roles.last().unwrap()["name"], json!("@everyone"));
    assert_eq!(
        reordered_roles.last().unwrap()["position"],
        json!(2147483647)
    );

    let update_owner_path = format!("/api/v1/guilds/{guild_slug}/roles/{owner_role_id}");
    let update_owner_body = json!({ "permissions_bitflag": 0 }).to_string();
    let res =
        http_patch_with_bearer(&addr, &update_owner_path, &update_owner_body, &owner_token).await;
    assert_eq!(response_status(&res), 422);

    let update_path = format!("/api/v1/guilds/{guild_slug}/roles/{custom_role_id}");
    let update_body =
        json!({ "name": "Moderation Team", "color": "#6633ff", "permissions_bitflag": 82 })
            .to_string();
    let res = http_patch_with_bearer(&addr, &update_path, &update_body, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let updated: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(updated["data"]["name"], json!("Moderation Team"));
    assert_eq!(updated["data"]["color"], json!("#6633ff"));
    assert_eq!(updated["data"]["permissions_bitflag"], json!(82));

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let member_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("member-role-crud")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO role_assignments (guild_id, user_id, role_id, assigned_at) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(guild_id)
    .bind(member_id)
    .bind(&custom_role_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();
    let assigned_before =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM role_assignments WHERE role_id = ?1")
            .bind(&custom_role_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(assigned_before, 1);

    let delete_path = format!("/api/v1/guilds/{guild_slug}/roles/{custom_role_id}");
    let res = http_delete_with_bearer(&addr, &delete_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let deleted: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(deleted["data"]["deleted_id"], json!(custom_role_id));
    assert_eq!(deleted["data"]["removed_assignment_count"], json!(1));

    let assigned_after =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM role_assignments WHERE role_id = ?1")
            .bind(&custom_role_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(assigned_after, 0);
    drop(pool);

    let delete_everyone_path = format!("/api/v1/guilds/{guild_slug}/roles/{everyone_role_id}");
    let res = http_delete_with_bearer(&addr, &delete_everyone_path, &owner_token).await;
    assert_eq!(response_status(&res), 422);
}

#[tokio::test]
async fn member_role_assignment_enforces_hierarchy_and_invalidates_permission_cache() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-member-roles", [71u8; 32]).await;
    let manager_token = register_and_authenticate(&addr, "manager-member-roles", [72u8; 32]).await;
    let target_token = register_and_authenticate(&addr, "target-member-roles", [73u8; 32]).await;

    let guild_body = json!({ "name": "Member Roles Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild["data"]["id"].as_str().unwrap().to_string();

    let roles_path = format!("/api/v1/guilds/{guild_slug}/roles");
    let create_high_body = json!({ "name": "High Guard", "color": "#a855f7" }).to_string();
    let res = http_post_with_bearer(&addr, &roles_path, &create_high_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let high_role: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let high_role_id = high_role["data"]["id"].as_str().unwrap().to_string();

    let create_manager_body = json!({ "name": "Role Manager", "color": "#3366ff" }).to_string();
    let res = http_post_with_bearer(&addr, &roles_path, &create_manager_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let manager_role: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let manager_role_id = manager_role["data"]["id"].as_str().unwrap().to_string();

    let create_helper_body = json!({ "name": "Invite Helper", "color": "#22aa88" }).to_string();
    let res = http_post_with_bearer(&addr, &roles_path, &create_helper_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let helper_role: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let helper_role_id = helper_role["data"]["id"].as_str().unwrap().to_string();

    let update_manager_path = format!("/api/v1/guilds/{guild_slug}/roles/{manager_role_id}");
    let update_manager_permissions = json!({ "permissions_bitflag": (16 + 64) }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &update_manager_path,
        &update_manager_permissions,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);

    let update_helper_path = format!("/api/v1/guilds/{guild_slug}/roles/{helper_role_id}");
    let update_helper_permissions = json!({ "permissions_bitflag": 64 }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &update_helper_path,
        &update_helper_permissions,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let manager_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("manager-member-roles")
        .fetch_one(&pool)
        .await
        .unwrap();
    let target_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("target-member-roles")
        .fetch_one(&pool)
        .await
        .unwrap();

    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code) VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&manager_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code) VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&target_id)
    .bind("2026-02-28T00:00:01Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO role_assignments (guild_id, user_id, role_id, assigned_at) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(&guild_id)
    .bind(&manager_id)
    .bind(&manager_role_id)
    .bind("2026-02-28T00:00:02Z")
    .execute(&pool)
    .await
    .unwrap();
    drop(pool);

    let delegated_create_role =
        json!({ "name": "Delegated Create", "color": "#445566" }).to_string();
    let res =
        http_post_with_bearer(&addr, &roles_path, &delegated_create_role, &manager_token).await;
    assert_eq!(response_status(&res), 403);

    let delegated_update_role = json!({ "name": "Delegated Update" }).to_string();
    let delegated_update_path = format!("/api/v1/guilds/{guild_slug}/roles/{helper_role_id}");
    let res = http_patch_with_bearer(
        &addr,
        &delegated_update_path,
        &delegated_update_role,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 403);

    let res = http_delete_with_bearer(&addr, &delegated_update_path, &manager_token).await;
    assert_eq!(response_status(&res), 403);

    let delegated_reorder_roles = json!({
        "role_ids": [
            manager_role_id.clone(),
            helper_role_id.clone(),
            high_role_id.clone(),
        ],
    })
    .to_string();
    let delegated_reorder_path = format!("/api/v1/guilds/{guild_slug}/roles/reorder");
    let res = http_patch_with_bearer(
        &addr,
        &delegated_reorder_path,
        &delegated_reorder_roles,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 403);

    let members_path = format!("/api/v1/guilds/{guild_slug}/members");
    let res = http_response_with_bearer(&addr, &members_path, &manager_token).await;
    assert_eq!(response_status(&res), 200);
    let listed: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let listed_members = listed["data"]["members"].as_array().unwrap();
    assert!(!listed_members.is_empty());
    for member in listed_members {
        let Some(presence_status) = member["presence_status"].as_str() else {
            panic!("presence_status should be present for every member");
        };
        assert!(matches!(presence_status, "online" | "idle" | "offline"));
    }
    let assignable_role_ids = listed["data"]["assignable_role_ids"].as_array().unwrap();
    assert!(assignable_role_ids.contains(&json!(helper_role_id)));
    assert!(!assignable_role_ids.contains(&json!(high_role_id)));
    assert!(!assignable_role_ids.contains(&json!(manager_role_id)));

    let update_target_path = format!("/api/v1/guilds/{guild_slug}/members/{target_id}/roles");
    let high_role_assignment = json!({ "role_ids": [high_role_id.clone()] }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &update_target_path,
        &high_role_assignment,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 403);

    let manager_role_assignment = json!({ "role_ids": [manager_role_id.clone()] }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &update_target_path,
        &manager_role_assignment,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 403);

    let unknown_role_assignment = json!({ "role_ids": ["unknown-role-id"] }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &update_target_path,
        &unknown_role_assignment,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 422);

    let helper_assignment = json!({ "role_ids": [helper_role_id.clone()] }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &update_target_path,
        &helper_assignment,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);
    let assigned: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        assigned["data"]["role_ids"],
        json!([helper_role_id.clone()])
    );
    assert_eq!(assigned["data"]["presence_status"], json!("offline"));

    let res = http_patch_with_bearer(
        &addr,
        &update_target_path,
        &helper_assignment,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);

    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let assigned_count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM role_assignments WHERE guild_id = ?1 AND user_id = ?2 AND role_id = ?3",
    )
    .bind(&guild_id)
    .bind(&target_id)
    .bind(&helper_role_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(assigned_count, 1);
    drop(pool);

    let invite_create_body = json!({ "type": "single_use" }).to_string();
    let invites_path = format!("/api/v1/guilds/{guild_slug}/invites");
    let res = http_post_with_bearer(&addr, &invites_path, &invite_create_body, &target_token).await;
    assert_eq!(response_status(&res), 201);

    let remove_helper_assignment = json!({ "role_ids": [] }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &update_target_path,
        &remove_helper_assignment,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);
    let removed: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(removed["data"]["role_ids"], json!([]));
    assert_eq!(removed["data"]["presence_status"], json!("offline"));

    let res = http_post_with_bearer(&addr, &invites_path, &invite_create_body, &target_token).await;
    assert_eq!(response_status(&res), 403);

    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let assigned_after_removal = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM role_assignments WHERE guild_id = ?1 AND user_id = ?2 AND role_id = ?3",
    )
    .bind(&guild_id)
    .bind(&target_id)
    .bind(&helper_role_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(assigned_after_removal, 0);
}

#[tokio::test]
async fn guild_permission_bitflags_authorize_member_mutations_and_invalidate_cache() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-perms", [61u8; 32]).await;
    let manager_token = register_and_authenticate(&addr, "manager-perms", [62u8; 32]).await;

    let guild_body = json!({ "name": "Permissions Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild["data"]["id"].as_str().unwrap().to_string();

    let roles_path = format!("/api/v1/guilds/{guild_slug}/roles");
    let create_role_body = json!({ "name": "Guild Manager", "color": "#3366ff" }).to_string();
    let res = http_post_with_bearer(&addr, &roles_path, &create_role_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let created_role: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let manager_role_id = created_role["data"]["id"].as_str().unwrap().to_string();

    let manager_permission_mask = 2 + 32 + 64;
    let role_update_path = format!("/api/v1/guilds/{guild_slug}/roles/{manager_role_id}");
    let role_update_body = json!({ "permissions_bitflag": manager_permission_mask }).to_string();
    let res =
        http_patch_with_bearer(&addr, &role_update_path, &role_update_body, &owner_token).await;
    assert_eq!(response_status(&res), 200);

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let manager_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("manager-perms")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code) VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&manager_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO role_assignments (guild_id, user_id, role_id, assigned_at) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(&guild_id)
    .bind(&manager_id)
    .bind(&manager_role_id)
    .bind("2026-02-28T00:00:01Z")
    .execute(&pool)
    .await
    .unwrap();
    drop(pool);

    let update_guild_body = json!({ "name": "Permissions Guild Updated" }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}"),
        &update_guild_body,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);
    // Renaming the guild updates its slug, so rebind guild_slug to the new one
    // returned in the response for all subsequent requests, and recompute the
    // paths that were captured before the rename.
    let updated_guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = updated_guild["data"]["slug"].as_str().unwrap().to_string();
    let role_update_path = format!("/api/v1/guilds/{guild_slug}/roles/{manager_role_id}");

    let create_channel_body = json!({ "name": "Operations", "channel_type": "text" }).to_string();
    let res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels"),
        &create_channel_body,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 201);

    let create_category_body = json!({ "name": "Ops" }).to_string();
    let res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/categories"),
        &create_category_body,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 201);

    let create_invite_body = json!({ "type": "reusable" }).to_string();
    let invites_path = format!("/api/v1/guilds/{guild_slug}/invites");
    let res =
        http_post_with_bearer(&addr, &invites_path, &create_invite_body, &manager_token).await;
    assert_eq!(response_status(&res), 201);

    let denied_role_update_body = json!({ "name": "Cannot Edit Roles" }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &role_update_path,
        &denied_role_update_body,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 403);

    let reduced_permission_mask = 32 + 64;
    let remove_manage_channels_body =
        json!({ "permissions_bitflag": reduced_permission_mask }).to_string();
    let res = http_patch_with_bearer(
        &addr,
        &role_update_path,
        &remove_manage_channels_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);

    let blocked_channel_body = json!({ "name": "Incidents", "channel_type": "text" }).to_string();
    let res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels"),
        &blocked_channel_body,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 403);

    let another_invite_body = json!({ "type": "single_use" }).to_string();
    let res =
        http_post_with_bearer(&addr, &invites_path, &another_invite_body, &manager_token).await;
    assert_eq!(response_status(&res), 201);

    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    sqlx::query("DELETE FROM guild_members WHERE guild_id = ?1 AND user_id = ?2")
        .bind(&guild_id)
        .bind(&manager_id)
        .execute(&pool)
        .await
        .unwrap();
    drop(pool);

    let post_removal_invite_body = json!({ "type": "single_use" }).to_string();
    let res = http_post_with_bearer(
        &addr,
        &invites_path,
        &post_removal_invite_body,
        &manager_token,
    )
    .await;
    assert_eq!(response_status(&res), 403);
}

#[tokio::test]
async fn invites_mutations_require_authentication() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let create_body = json!({ "type": "reusable" }).to_string();
    let res = http_post(&addr, "/api/v1/guilds/lobby/invites", &create_body).await;
    assert_eq!(response_status(&res), 401);

    let res = http_response(&addr, "/api/v1/guilds/lobby/invites").await;
    assert_eq!(response_status(&res), 401);

    let res =
        http_delete_with_bearer(&addr, "/api/v1/guilds/lobby/invites/test", "bad-token").await;
    assert_eq!(response_status(&res), 401);
}

#[tokio::test]
async fn invites_owner_can_create_list_and_revoke_with_single_use_metadata() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-invites", [56u8; 32]).await;
    let guild_body = json!({ "name": "Invite Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();

    let invites_path = format!("/api/v1/guilds/{guild_slug}/invites");

    let create_reusable = json!({ "type": "reusable" }).to_string();
    let res = http_post_with_bearer(&addr, &invites_path, &create_reusable, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let reusable: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let reusable_code = reusable["data"]["code"].as_str().unwrap().to_string();
    assert_eq!(reusable["data"]["type"], json!("reusable"));
    assert_eq!(reusable["data"]["uses_remaining"], json!(0));
    assert_eq!(reusable["data"]["creator_username"], json!("owner-invites"));
    assert_eq!(
        reusable["data"]["invite_url"],
        json!(format!("/invite/{reusable_code}"))
    );

    let create_single_use = json!({ "type": "single_use" }).to_string();
    let res = http_post_with_bearer(&addr, &invites_path, &create_single_use, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let single_use: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let single_use_code = single_use["data"]["code"].as_str().unwrap().to_string();
    assert_eq!(single_use["data"]["type"], json!("single_use"));
    assert_eq!(single_use["data"]["uses_remaining"], json!(1));

    let res = http_response_with_bearer(&addr, &invites_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let listed: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let invites = listed["data"].as_array().unwrap();
    assert_eq!(invites.len(), 2);
    let listed_single_use = invites
        .iter()
        .find(|item| item["code"] == json!(single_use_code))
        .unwrap();
    assert_eq!(listed_single_use["type"], json!("single_use"));
    assert_eq!(listed_single_use["uses_remaining"], json!(1));
    assert_eq!(listed_single_use["revoked"], json!(false));

    let revoke_path = format!("{invites_path}/{single_use_code}");
    let res = http_delete_with_bearer(&addr, &revoke_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let revoked: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(revoked["data"]["code"], json!(single_use_code));
    assert_eq!(revoked["data"]["revoked"], json!(true));

    let res = http_response_with_bearer(&addr, &invites_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let listed_after_revoke: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let invites_after_revoke = listed_after_revoke["data"].as_array().unwrap();
    assert_eq!(invites_after_revoke.len(), 1);
    assert_eq!(invites_after_revoke[0]["code"], json!(reusable_code));
}

#[tokio::test]
async fn invites_mutations_reject_non_owner() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-invites", [57u8; 32]).await;
    let other_token = register_and_authenticate(&addr, "other-invites", [58u8; 32]).await;
    let guild_body = json!({ "name": "Invite Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();

    let invites_path = format!("/api/v1/guilds/{guild_slug}/invites");
    let create_reusable = json!({ "type": "reusable" }).to_string();
    let res = http_post_with_bearer(&addr, &invites_path, &create_reusable, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let created: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let invite_code = created["data"]["code"].as_str().unwrap();

    let create_other = json!({ "type": "single_use" }).to_string();
    let res = http_post_with_bearer(&addr, &invites_path, &create_other, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let res = http_response_with_bearer(&addr, &invites_path, &other_token).await;
    assert_eq!(response_status(&res), 403);

    let delete_path = format!("{invites_path}/{invite_code}");
    let res = http_delete_with_bearer(&addr, &delete_path, &other_token).await;
    assert_eq!(response_status(&res), 403);
}

#[tokio::test]
async fn invite_resolution_and_join_flow_supports_membership_reads_and_single_use_semantics() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-join", [59u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "member-join", [60u8; 32]).await;
    let third_token = register_and_authenticate(&addr, "third-join", [61u8; 32]).await;

    let guild_body = json!({ "name": "Join Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();

    let create_invite_body = json!({ "type": "single_use" }).to_string();
    let res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &create_invite_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 201);
    let invite: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let invite_code = invite["data"]["code"].as_str().unwrap().to_string();

    let res = http_response(&addr, &format!("/api/v1/invites/{invite_code}")).await;
    assert_eq!(response_status(&res), 200);
    let metadata: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(metadata["data"]["guild_slug"], json!(guild_slug));
    assert_eq!(metadata["data"]["guild_name"], json!("Join Guild"));
    assert_eq!(metadata["data"]["default_channel_slug"], json!("general"));
    assert_eq!(metadata["data"]["welcome_screen"]["enabled"], json!(false));

    let res = http_response_with_bearer(&addr, "/api/v1/guilds", &member_token).await;
    assert_eq!(response_status(&res), 200);
    let before_join: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(before_join["data"].as_array().unwrap().len(), 0);

    let res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);
    let joined: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(joined["data"]["guild_slug"], json!(guild_slug));
    assert_eq!(joined["data"]["default_channel_slug"], json!("general"));
    assert_eq!(joined["data"]["already_member"], json!(false));

    let res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);
    let joined_again: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(joined_again["data"]["already_member"], json!(true));

    let res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &third_token,
    )
    .await;
    assert_eq!(response_status(&res), 422);
    let exhausted: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        exhausted["error"]["message"],
        json!("This invite link is invalid or has expired")
    );

    let res = http_response_with_bearer(&addr, "/api/v1/guilds", &member_token).await;
    assert_eq!(response_status(&res), 200);
    let after_join: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(after_join["data"].as_array().unwrap().len(), 1);
    assert_eq!(after_join["data"][0]["slug"], json!(guild_slug));
    assert_eq!(after_join["data"][0]["is_owner"], json!(false));

    let channels_path = format!("/api/v1/guilds/{guild_slug}/channels");
    let res = http_response_with_bearer(&addr, &channels_path, &member_token).await;
    assert_eq!(response_status(&res), 200);

    let categories_path = format!("/api/v1/guilds/{guild_slug}/categories");
    let res = http_response_with_bearer(&addr, &categories_path, &member_token).await;
    assert_eq!(response_status(&res), 200);

    let create_channel_body = json!({ "name": "ops", "channel_type": "text" }).to_string();
    let res =
        http_post_with_bearer(&addr, &channels_path, &create_channel_body, &member_token).await;
    assert_eq!(response_status(&res), 403);
}

#[tokio::test]
async fn invite_join_rejects_banned_identity_without_consuming_single_use_invite() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-ban-join", [97u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "member-ban-join", [98u8; 32]).await;

    let member_profile =
        http_response_with_bearer(&addr, "/api/v1/users/me/profile", &member_token).await;
    assert_eq!(response_status(&member_profile), 200);
    let member_profile_body: serde_json::Value =
        serde_json::from_str(response_body(&member_profile)).unwrap();
    let member_user_id = member_profile_body["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let guild_body = json!({ "name": "Ban Rejoin Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();

    let initial_invite_body = json!({ "type": "single_use" }).to_string();
    let initial_invite = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &initial_invite_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&initial_invite), 201);
    let initial_invite_payload: serde_json::Value =
        serde_json::from_str(response_body(&initial_invite)).unwrap();
    let initial_invite_code = initial_invite_payload["data"]["code"]
        .as_str()
        .unwrap()
        .to_string();

    let join_initial = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{initial_invite_code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&join_initial), 200);

    let ban_body = json!({
        "target_user_id": member_user_id,
        "reason": "ban evasion",
        "delete_message_window": "none"
    })
    .to_string();
    let ban_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/moderation/bans"),
        &ban_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&ban_res), 201);

    let rejoin_invite_body = json!({ "type": "single_use" }).to_string();
    let rejoin_invite = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &rejoin_invite_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&rejoin_invite), 201);
    let rejoin_invite_payload: serde_json::Value =
        serde_json::from_str(response_body(&rejoin_invite)).unwrap();
    let rejoin_invite_code = rejoin_invite_payload["data"]["code"]
        .as_str()
        .unwrap()
        .to_string();

    let denied_rejoin = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{rejoin_invite_code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&denied_rejoin), 422);
    let denied_payload: serde_json::Value =
        serde_json::from_str(response_body(&denied_rejoin)).unwrap();
    assert_eq!(
        denied_payload["error"]["message"],
        json!("You are banned from this guild")
    );

    let list_invites = http_response_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&list_invites), 200);
    let listed_invites: serde_json::Value =
        serde_json::from_str(response_body(&list_invites)).unwrap();
    let active_invites = listed_invites["data"].as_array().unwrap();
    let rejoin_invite_entry = active_invites
        .iter()
        .find(|entry| entry["code"] == json!(rejoin_invite_code))
        .expect("rejoin invite should still exist and be active");
    assert_eq!(rejoin_invite_entry["uses_remaining"], json!(1));
}

#[tokio::test]
async fn invite_endpoints_return_exact_invalid_message_for_unknown_codes() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "invalid-invite", [62u8; 32]).await;
    let res = http_response(&addr, "/api/v1/invites/does-not-exist").await;
    assert_eq!(response_status(&res), 422);
    let invalid_resolve: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        invalid_resolve["error"]["message"],
        json!("This invite link is invalid or has expired")
    );

    let res =
        http_post_with_bearer(&addr, "/api/v1/invites/does-not-exist/join", "{}", &token).await;
    assert_eq!(response_status(&res), 422);
    let invalid_join: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        invalid_join["error"]["message"],
        json!("This invite link is invalid or has expired")
    );
}

#[tokio::test]
async fn invite_path_serves_open_graph_metadata_for_valid_invites() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "owner-og", [63u8; 32]).await;
    let guild_body = json!({ "name": "OG Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();

    let create_invite_body = json!({ "type": "reusable" }).to_string();
    let res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &create_invite_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 201);
    let invite: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let invite_code = invite["data"]["code"].as_str().unwrap();

    let res = http_response(&addr, &format!("/invite/{invite_code}")).await;
    assert_eq!(response_status(&res), 200);
    let body = response_body(&res);
    assert!(body.contains("og:title"));
    assert!(body.contains("Join OG Guild on Discool"));
    assert!(body.contains(&format!("/?invite={invite_code}")));
}

#[tokio::test]
async fn guild_icon_is_visible_through_an_active_invite_and_to_members() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "icon-owner", [1u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "icon-member", [2u8; 32]).await;

    let guild_body = json!({ "name": "Icon Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();
    let guild_icon_path = format!("/api/v1/guilds/{guild_slug}/icon");

    let invite_body = json!({ "type": "single_use" }).to_string();
    let invites_path = format!("/api/v1/guilds/{guild_slug}/invites");
    let res = http_post_with_bearer(&addr, &invites_path, &invite_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let invite: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let invite_code = invite["data"]["code"].as_str().unwrap();
    let invite_path = format!("/api/v1/invites/{invite_code}");
    let invite_icon_path = format!("{invite_path}/icon");

    let res = http_response(&addr, &invite_path).await;
    let metadata: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert!(metadata["data"]["guild_icon_url"].is_null());
    assert_eq!(http_status(&addr, &invite_icon_path).await, 404);

    let res = upload_png(&addr, &guild_icon_path, "icon", 7, &owner_token).await;
    assert_eq!(response_status(&res), 200);

    // Whoever follows the invite has no session.
    let res = http_response(&addr, &invite_path).await;
    let metadata: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(metadata["data"]["guild_icon_url"], json!(invite_icon_path));
    let res = http_response(&addr, &invite_icon_path).await;
    assert_eq!(response_status(&res), 200);
    assert_eq!(
        response_header(&res, "content-type").as_deref(),
        Some("image/png")
    );
    let res = http_response(&addr, &format!("/invite/{invite_code}")).await;
    assert!(response_body(&res).contains(&invite_icon_path));

    assert_eq!(http_status(&addr, &guild_icon_path).await, 401);
    let res = http_response_with_bearer(&addr, &guild_icon_path, &member_token).await;
    assert_eq!(response_status(&res), 403);

    // Joining uses the invite up, and from then on the guild's own URL works.
    let join_path = format!("{invite_path}/join");
    let res = http_post_with_bearer(&addr, &join_path, "{}", &member_token).await;
    assert_eq!(response_status(&res), 200);
    let joined: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(joined["data"]["guild_icon_url"], json!(guild_icon_path));
    let res = http_get_bytes_with_bearer(&addr, &guild_icon_path, &member_token).await;
    let (header, body) = response_header_and_body_bytes(&res);
    assert_eq!(response_status(&header), 200);
    assert_eq!(body, png_bytes(7));
    assert_eq!(http_status(&addr, &invite_icon_path).await, 404);
}

#[tokio::test]
async fn users_profile_requires_authentication() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let res = http_response(&addr, "/api/v1/users/me/profile").await;
    assert_eq!(response_status(&res), 401);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "UNAUTHORIZED", "message": "Missing Authorization header", "details": {} } })
    );
}

#[tokio::test]
async fn users_data_export_requires_authentication() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let res = http_post(&addr, "/api/v1/users/me/data-export", "{}").await;
    assert_eq!(response_status(&res), 401);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "UNAUTHORIZED", "message": "Missing Authorization header", "details": {} } })
    );
}

#[tokio::test]
async fn users_account_delete_requires_authentication() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let res = http_delete(&addr, "/api/v1/users/me").await;
    assert_eq!(response_status(&res), 401);

    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(
        value,
        json!({ "error": { "code": "UNAUTHORIZED", "message": "Missing Authorization header", "details": {} } })
    );
}

#[tokio::test]
async fn users_account_delete_deletes_account_data_and_invalidates_session() {
    use serde_json::json;
    use std::io::Write;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    let cfg_path = dir.join("config.toml");
    write_server_config_with_db_url(&cfg_path, "127.0.0.1", port, None, "sqlite://./discool.db");
    let mut cfg = fs::OpenOptions::new().append(true).open(&cfg_path).unwrap();
    cfg.write_all(
        b"\n[attachments]\nupload_dir = \"./attachments-test\"\nmax_size_bytes = 1048576\n",
    )
    .unwrap();

    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "delete-owner", [212u8; 32]).await;
    let delete_token = register_and_authenticate(&addr, "delete-user", [213u8; 32]).await;
    let peer_token = register_and_authenticate(&addr, "delete-peer", [214u8; 32]).await;

    let owner_profile =
        http_response_with_bearer(&addr, "/api/v1/users/me/profile", &owner_token).await;
    assert_eq!(response_status(&owner_profile), 200);
    let owner_profile_json: serde_json::Value =
        serde_json::from_str(response_body(&owner_profile)).unwrap();
    let owner_user_id = owner_profile_json["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let delete_profile =
        http_response_with_bearer(&addr, "/api/v1/users/me/profile", &delete_token).await;
    assert_eq!(response_status(&delete_profile), 200);
    let delete_profile_json: serde_json::Value =
        serde_json::from_str(response_body(&delete_profile)).unwrap();
    let delete_user_id = delete_profile_json["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let peer_profile =
        http_response_with_bearer(&addr, "/api/v1/users/me/profile", &peer_token).await;
    assert_eq!(response_status(&peer_profile), 200);
    let peer_profile_json: serde_json::Value =
        serde_json::from_str(response_body(&peer_profile)).unwrap();
    let peer_user_id = peer_profile_json["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let guild_res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &json!({ "name": "Account Delete Test Guild" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_id = guild_json["data"]["id"].as_str().unwrap().to_string();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let invite_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &json!({ "type": "reusable" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&invite_res), 201);
    let invite_json: serde_json::Value = serde_json::from_str(response_body(&invite_res)).unwrap();
    let invite_code = invite_json["data"]["code"].as_str().unwrap().to_string();

    let join_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &delete_token,
    )
    .await;
    assert_eq!(response_status(&join_res), 200);

    let create_block_res = http_post_with_bearer(
        &addr,
        "/api/v1/users/me/blocks",
        &json!({ "blocked_user_id": peer_user_id }).to_string(),
        &delete_token,
    )
    .await;
    assert_eq!(response_status(&create_block_res), 200);

    let boundary = "----discool-delete-account-boundary";
    let mut attachment_body = Vec::new();
    attachment_body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"delete-me.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    attachment_body.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x01]);
    attachment_body.extend_from_slice(
        format!(
            "\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"content\"\r\n\r\ndelete me"
        )
        .as_bytes(),
    );
    attachment_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let attachment_res = http_post_multipart_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels/general/messages/attachments"),
        boundary,
        &attachment_body,
        &delete_token,
    )
    .await;
    assert_eq!(response_status(&attachment_res), 201);

    let db_url = format!("sqlite://{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&db_url).await.unwrap();

    let channel_id: String = sqlx::query_scalar(
        "SELECT id FROM channels WHERE guild_id = ?1 AND slug = 'general' LIMIT 1",
    )
    .bind(&guild_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let seeded_message_id = "delete-story-seeded-message";
    sqlx::query(
        "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )
    .bind(seeded_message_id)
    .bind(&guild_id)
    .bind(&channel_id)
    .bind(&owner_user_id)
    .bind("owner message")
    .bind(0_i64)
    .bind("2026-03-02T00:00:00Z")
    .bind("2026-03-02T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO message_reactions (message_id, user_id, emoji, created_at)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(seeded_message_id)
    .bind(&delete_user_id)
    .bind(":fire:")
    .bind("2026-03-02T00:00:01Z")
    .execute(&pool)
    .await
    .unwrap();

    let (dm_low_id, dm_high_id) = if delete_user_id < peer_user_id {
        (delete_user_id.as_str(), peer_user_id.as_str())
    } else {
        (peer_user_id.as_str(), delete_user_id.as_str())
    };
    sqlx::query(
        "INSERT INTO dm_channels (id, slug, user_low_id, user_high_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind("delete-account-dm-channel")
    .bind("delete-account-dm-channel")
    .bind(dm_low_id)
    .bind(dm_high_id)
    .bind("2026-03-02T00:00:02Z")
    .bind("2026-03-02T00:00:02Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO dm_messages (id, dm_channel_id, author_user_id, content, is_system, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )
    .bind("delete-account-dm-message")
    .bind("delete-account-dm-channel")
    .bind(&delete_user_id)
    .bind("dm content")
    .bind(0_i64)
    .bind("2026-03-02T00:00:03Z")
    .bind("2026-03-02T00:00:03Z")
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO user_recovery_email (
             user_id,
             normalized_email,
             email_masked,
             verified_at,
             encrypted_private_key,
             encryption_algorithm,
             encryption_version,
             key_nonce,
             created_at,
             updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )
    .bind(&delete_user_id)
    .bind("delete-user@example.com")
    .bind("d***@example.com")
    .bind(Some("2026-03-02T00:00:00Z"))
    .bind(Some("ciphertext"))
    .bind(Some("aes-256-gcm"))
    .bind(Some(1_i64))
    .bind(Some("nonce"))
    .bind("2026-03-02T00:00:00Z")
    .bind("2026-03-02T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();

    let attachment_storage_key: String = sqlx::query_scalar(
        "SELECT ma.storage_key
         FROM message_attachments ma
         JOIN messages m ON m.id = ma.message_id
         WHERE m.author_user_id = ?1
         LIMIT 1",
    )
    .bind(&delete_user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let attachment_path = dir.join("attachments-test").join(&attachment_storage_key);
    assert!(attachment_path.exists());

    let delete_res = http_delete_with_bearer_and_json(
        &addr,
        "/api/v1/users/me",
        &json!({ "confirm_username": "delete-user" }).to_string(),
        &delete_token,
    )
    .await;
    assert_eq!(response_status(&delete_res), 204);

    let stale_token_profile =
        http_response_with_bearer(&addr, "/api/v1/users/me/profile", &delete_token).await;
    assert_eq!(response_status(&stale_token_profile), 401);

    let users_remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE id = ?1")
        .bind(&delete_user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let sessions_remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE user_id = ?1")
            .bind(&delete_user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let guild_memberships_remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM guild_members WHERE user_id = ?1")
            .bind(&delete_user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let messages_remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE author_user_id = ?1")
            .bind(&delete_user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let dm_messages_remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM dm_messages WHERE author_user_id = ?1")
            .bind(&delete_user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let reactions_remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM message_reactions WHERE user_id = ?1")
            .bind(&delete_user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let blocks_remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM user_blocks WHERE owner_user_id = ?1 OR blocked_user_id = ?1",
    )
    .bind(&delete_user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let recovery_remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM user_recovery_email WHERE user_id = ?1")
            .bind(&delete_user_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    assert_eq!(users_remaining, 0);
    assert_eq!(sessions_remaining, 0);
    assert_eq!(guild_memberships_remaining, 0);
    assert_eq!(messages_remaining, 0);
    assert_eq!(dm_messages_remaining, 0);
    assert_eq!(reactions_remaining, 0);
    assert_eq!(blocks_remaining, 0);
    assert_eq!(recovery_remaining, 0);
    assert!(!attachment_path.exists());
}

#[tokio::test]
async fn users_account_delete_returns_conflict_for_owned_guilds() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "owner-delete", [215u8; 32]).await;
    let guild_res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &json!({ "name": "Owned Guild" }).to_string(),
        &token,
    )
    .await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap();

    let delete_res = http_delete_with_bearer_and_json(
        &addr,
        "/api/v1/users/me",
        &json!({ "confirm_username": "owner-delete" }).to_string(),
        &token,
    )
    .await;
    assert_eq!(response_status(&delete_res), 409);
    let delete_json: serde_json::Value = serde_json::from_str(response_body(&delete_res)).unwrap();
    assert_eq!(delete_json["error"]["code"], json!("CONFLICT"));
    assert!(
        delete_json["error"]["message"]
            .as_str()
            .unwrap()
            .contains(guild_slug)
    );

    let profile_res = http_response_with_bearer(&addr, "/api/v1/users/me/profile", &token).await;
    assert_eq!(response_status(&profile_res), 200);
}

#[tokio::test]
async fn users_profile_patch_persists_display_name_and_avatar_color() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "liam", [1u8; 32]).await;
    let patch_body =
        json!({ "display_name": "Liam from Guild", "avatar_color": "#3B82F6" }).to_string();

    let res = http_patch_with_bearer(&addr, "/api/v1/users/me/profile", &patch_body, &token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"]["display_name"], json!("Liam from Guild"));
    assert_eq!(value["data"]["avatar_color"], json!("#3B82F6"));

    let res = http_response_with_bearer(&addr, "/api/v1/users/me/profile", &token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"]["display_name"], json!("Liam from Guild"));
    assert_eq!(value["data"]["avatar_color"], json!("#3B82F6"));
}

#[tokio::test]
async fn users_profile_patch_rejects_invalid_display_name() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "liam", [1u8; 32]).await;
    let patch_body = json!({ "display_name": "   " }).to_string();

    let res = http_patch_with_bearer(&addr, "/api/v1/users/me/profile", &patch_body, &token).await;
    assert_eq!(response_status(&res), 422);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["error"]["code"], json!("VALIDATION_ERROR"));
}

#[tokio::test]
async fn users_avatar_upload_rejects_unsupported_type() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "liam", [1u8; 32]).await;
    let boundary = "----discool-boundary";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"avatar\"; filename=\"avatar.gif\"\r\nContent-Type: image/gif\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(b"GIF89a");
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let res =
        http_post_multipart_with_bearer(&addr, "/api/v1/users/me/avatar", boundary, &body, &token)
            .await;
    assert_eq!(response_status(&res), 422);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["error"]["code"], json!("VALIDATION_ERROR"));
}

#[tokio::test]
async fn users_avatar_upload_rejects_oversized_file() {
    use serde_json::json;
    use std::io::Write;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let cfg_path = dir.join("config.toml");
    write_server_config(&cfg_path, "127.0.0.1", port, None);
    let mut cfg = fs::OpenOptions::new().append(true).open(&cfg_path).unwrap();
    cfg.write_all(b"\n[avatar]\nmax_size_bytes = 10\n").unwrap();

    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "liam", [1u8; 32]).await;
    let boundary = "----discool-boundary";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"avatar\"; filename=\"avatar.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4, 5, 6,
    ]);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let res =
        http_post_multipart_with_bearer(&addr, "/api/v1/users/me/avatar", boundary, &body, &token)
            .await;
    assert_eq!(response_status(&res), 422);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["error"]["code"], json!("VALIDATION_ERROR"));
}

#[tokio::test]
async fn users_avatar_upload_accepts_png_and_exposes_avatar_url() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "liam", [1u8; 32]).await;
    let boundary = "----discool-boundary";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"avatar\"; filename=\"avatar.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let res =
        http_post_multipart_with_bearer(&addr, "/api/v1/users/me/avatar", boundary, &body, &token)
            .await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let user_id = value["data"]["id"].as_str().unwrap();
    let avatar_url = value["data"]["avatar_url"].as_str().unwrap().to_string();
    assert!(avatar_url.starts_with(&format!("/api/v1/users/{user_id}/avatar?v=")));

    let res = http_response_with_bearer(&addr, "/api/v1/users/me/profile", &token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"]["avatar_url"], json!(avatar_url));

    let res = http_response_with_bearer(&addr, "/api/v1/users/me/avatar", &token).await;
    assert_eq!(response_status(&res), 200);
    let content_type = response_header(&res, "content-type").unwrap_or_default();
    assert!(content_type.starts_with("image/png"));

    let patch_body = json!({ "avatar_color": "#ef4444" }).to_string();
    let res = http_patch_with_bearer(&addr, "/api/v1/users/me/profile", &patch_body, &token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"]["avatar_color"], json!("#ef4444"));
    assert!(value["data"]["avatar_url"].is_null());

    let res = http_response_with_bearer(&addr, "/api/v1/users/me/profile", &token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert!(value["data"]["avatar_url"].is_null());

    let res = http_response_with_bearer(&addr, "/api/v1/users/me/avatar", &token).await;
    assert_eq!(response_status(&res), 404);
}

#[tokio::test]
async fn user_avatar_is_served_only_to_users_who_share_a_guild_or_dm() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "avatar-owner", [1u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "avatar-member", [2u8; 32]).await;
    let stranger_token = register_and_authenticate(&addr, "avatar-stranger", [3u8; 32]).await;

    let db_url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&db_url).await.unwrap();
    let owner_user_id = user_id_by_username(&pool, "avatar-owner").await;
    let member_user_id = user_id_by_username(&pool, "avatar-member").await;

    let guild_body = json!({ "name": "Avatar Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_id = guild["data"]["id"].as_str().unwrap();
    add_guild_member(&pool, guild_id, &member_user_id).await;

    let bare_url = format!("/api/v1/users/{member_user_id}/avatar");
    let res = http_response_with_bearer(&addr, &bare_url, &owner_token).await;
    assert_eq!(response_status(&res), 404, "nothing uploaded yet");

    let res = upload_png(&addr, "/api/v1/users/me/avatar", "avatar", 1, &member_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let first_url = value["data"]["avatar_url"].as_str().unwrap().to_string();

    let res = http_get_bytes_with_bearer(&addr, &first_url, &owner_token).await;
    let (header, body) = response_header_and_body_bytes(&res);
    assert_eq!(response_status(&header), 200);
    assert_eq!(body, png_bytes(1));
    assert_eq!(
        response_header(&header, "content-type").as_deref(),
        Some("image/png")
    );
    let cache_control = response_header(&header, "cache-control").unwrap();
    assert!(cache_control.contains("private") && cache_control.contains("immutable"));

    let res = http_response(&addr, &first_url).await;
    assert_eq!(response_status(&res), 401);
    let res = http_response_with_bearer(&addr, &first_url, &stranger_token).await;
    assert_eq!(response_status(&res), 404);

    // A new image gets a new URL. The old one must not be kept with the new image.
    let res = upload_png(&addr, "/api/v1/users/me/avatar", "avatar", 2, &member_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let second_url = value["data"]["avatar_url"].as_str().unwrap().to_string();
    assert_ne!(first_url, second_url);
    for url in [&first_url, &bare_url] {
        let res = http_get_bytes_with_bearer(&addr, url, &owner_token).await;
        let (header, body) = response_header_and_body_bytes(&res);
        assert_eq!(response_status(&header), 200);
        assert_eq!(body, png_bytes(2));
        let cache_control = response_header(&header, "cache-control").unwrap();
        assert!(cache_control.contains("must-revalidate"), "{url}");
    }

    // An open DM is enough once the shared guild is gone.
    let dm_body = json!({ "user_id": owner_user_id }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/dms", &dm_body, &member_token).await;
    assert_eq!(response_status(&res), 200);
    sqlx::query("DELETE FROM guild_members WHERE user_id = ?1")
        .bind(&member_user_id)
        .execute(&pool)
        .await
        .unwrap();
    let res = http_response_with_bearer(&addr, &second_url, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    sqlx::query("DELETE FROM dm_channels")
        .execute(&pool)
        .await
        .unwrap();
    let res = http_response_with_bearer(&addr, &second_url, &owner_token).await;
    assert_eq!(response_status(&res), 404);
    let res = http_response_with_bearer(&addr, &second_url, &member_token).await;
    assert_eq!(response_status(&res), 200, "your own is always there");
}

#[tokio::test]
async fn avatar_url_is_sent_wherever_users_see_each_other() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "faces-owner", [1u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "faces-member", [2u8; 32]).await;

    let db_url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&db_url).await.unwrap();
    let owner_user_id = user_id_by_username(&pool, "faces-owner").await;
    let member_user_id = user_id_by_username(&pool, "faces-member").await;

    let mut avatar_urls = Vec::new();
    for (marker, token) in [(1, &owner_token), (2, &member_token)] {
        let res = upload_png(&addr, "/api/v1/users/me/avatar", "avatar", marker, token).await;
        assert_eq!(response_status(&res), 200);
        let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
        assert!(value["data"]["avatar_url"].is_string());
        avatar_urls.push(value["data"]["avatar_url"].clone());
    }
    let (owner_avatar, member_avatar) = (&avatar_urls[0], &avatar_urls[1]);

    let guild_body = json!({ "name": "Faces Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_id = guild["data"]["id"].as_str().unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap();
    let guild_path = format!("/api/v1/guilds/{guild_slug}");
    add_guild_member(&pool, guild_id, &member_user_id).await;

    // Members. The owner has no guild_members row and is added separately.
    let res = http_get_with_bearer(&addr, &format!("{guild_path}/members"), &member_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let members = value["data"]["members"].as_array().unwrap();
    assert_eq!(members.len(), 2);
    for member in members {
        let expected = if member["user_id"] == json!(owner_user_id) {
            owner_avatar
        } else {
            member_avatar
        };
        assert_eq!(&member["avatar_url"], expected);
    }

    // Messages.
    sqlx::query(
        "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
         SELECT 'faces-message', guild_id, id, ?1, 'hello', 0, ?2, ?2 FROM channels WHERE slug = 'general'",
    )
    .bind(&member_user_id)
    .bind("2026-03-01T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();
    let messages_path = format!("{guild_path}/channels/general/messages");
    let res = http_get_with_bearer(&addr, &messages_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(&value["data"][0]["author_avatar_url"], member_avatar);

    // Direct messages.
    let dm_body = json!({ "user_id": member_user_id }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/dms", &dm_body, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(&value["data"]["participant"]["avatar_url"], member_avatar);
    let dm_slug = value["data"]["dm_slug"].as_str().unwrap().to_string();
    let res = http_get_with_bearer(&addr, "/api/v1/dms", &member_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(&value["data"][0]["participant"]["avatar_url"], owner_avatar);

    let (mut stream, response) = websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&response), 101);
    let _ = websocket_read_json_with_op(&mut stream, "hello", 1_500).await;
    for frame in [
        json!({ "op": "c_dm_subscribe", "d": { "dm_slug": dm_slug } }),
        json!({ "op": "c_dm_message_create", "d": { "dm_slug": dm_slug, "content": "hi" } }),
    ] {
        websocket_send_text_frame(&mut stream, &frame.to_string()).await;
    }
    let event = websocket_read_json_with_op(&mut stream, "dm_message_create", 1_500)
        .await
        .expect("the author should see the direct message");
    assert_eq!(&event["d"]["author_avatar_url"], owner_avatar);
    let dm_messages_path = format!("/api/v1/dms/{dm_slug}/messages");
    let res = http_get_with_bearer(&addr, &dm_messages_path, &member_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(&value["data"][0]["author_avatar_url"], owner_avatar);

    // Voice.
    let voice_body = json!({ "name": "Faces Room", "channel_type": "voice" }).to_string();
    let channels_path = format!("{guild_path}/channels");
    let res = http_post_with_bearer(&addr, &channels_path, &voice_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let voice_join = json!({
        "op": "c_voice_join",
        "d": { "guild_slug": guild_slug, "channel_slug": value["data"]["slug"] },
    });
    websocket_send_text_frame(&mut stream, &voice_join.to_string()).await;
    let snapshot = websocket_read_json_with_op(&mut stream, "voice_state_update", 1_500)
        .await
        .expect("participants should receive snapshots of their own call");
    assert_eq!(
        &snapshot["d"]["participants"][0]["avatar_url"],
        owner_avatar
    );

    // Moderation.
    let mute_body = json!({
        "target_user_id": member_user_id,
        "reason": "faces",
        "duration_seconds": 3600,
    })
    .to_string();
    let mutes_path = format!("{guild_path}/moderation/mutes");
    let res = http_post_with_bearer(&addr, &mutes_path, &mute_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let log_path = format!("{guild_path}/moderation/log");
    let res = http_get_with_bearer(&addr, &log_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(&value["data"][0]["actor_avatar_url"], owner_avatar);
    assert_eq!(&value["data"][0]["target_avatar_url"], member_avatar);

    // A report about a message only names the message, not its author.
    let reports_path = format!("{guild_path}/moderation/reports");
    let report_body = json!({ "reason": "faces" }).to_string();
    let report_path = format!("{reports_path}/messages/faces-message");
    let res = http_post_with_bearer(&addr, &report_path, &report_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let res = http_get_with_bearer(&addr, &reports_path, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(&value["data"][0]["reporter_avatar_url"], owner_avatar);
    assert_eq!(&value["data"][0]["target_avatar_url"], member_avatar);
}

#[tokio::test]
async fn users_blocks_create_list_and_delete_interval_records() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "block-owner", [74u8; 32]).await;
    let target_token = register_and_authenticate(&addr, "block-target", [75u8; 32]).await;

    let target_profile =
        http_response_with_bearer(&addr, "/api/v1/users/me/profile", &target_token).await;
    assert_eq!(response_status(&target_profile), 200);
    let target_profile_value: serde_json::Value =
        serde_json::from_str(response_body(&target_profile)).unwrap();
    let target_user_id = target_profile_value["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let res = http_response_with_bearer(&addr, "/api/v1/users/me/blocks", &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"], json!([]));

    let create_body = json!({ "blocked_user_id": target_user_id }).to_string();
    let res =
        http_post_with_bearer(&addr, "/api/v1/users/me/blocks", &create_body, &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"]["blocked_user_id"], json!(target_user_id));
    assert!(value["data"]["unblocked_at"].is_null());
    assert_eq!(
        value["data"]["blocked_user_username"],
        json!("block-target")
    );

    let self_block_body =
        json!({ "blocked_user_id": target_profile_value["data"]["id"] }).to_string();
    let res = http_post_with_bearer(
        &addr,
        "/api/v1/users/me/blocks",
        &self_block_body,
        &target_token,
    )
    .await;
    assert_eq!(response_status(&res), 422);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["error"]["code"], json!("VALIDATION_ERROR"));

    let res = http_response_with_bearer(&addr, "/api/v1/users/me/blocks", &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"].as_array().unwrap().len(), 1);
    assert!(value["data"][0]["unblocked_at"].is_null());

    let delete_path = format!("/api/v1/users/me/blocks/{target_user_id}");
    let res = http_delete_with_bearer(&addr, &delete_path, &owner_token).await;
    assert_eq!(response_status(&res), 204);

    let res = http_response_with_bearer(&addr, "/api/v1/users/me/blocks", &owner_token).await;
    assert_eq!(response_status(&res), 200);
    let value: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    assert_eq!(value["data"].as_array().unwrap().len(), 1);
    assert!(value["data"][0]["unblocked_at"].is_string());
}

#[tokio::test]
async fn message_attachment_upload_creates_message_broadcasts_and_serves_file() {
    use serde_json::json;
    use std::io::Write;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    let cfg_path = dir.join("config.toml");
    write_server_config_with_db_url(&cfg_path, "127.0.0.1", port, None, "sqlite://./discool.db");
    let mut cfg = fs::OpenOptions::new().append(true).open(&cfg_path).unwrap();
    cfg.write_all(
        b"\n[attachments]\nupload_dir = \"./attachments-test\"\nmax_size_bytes = 1048576\n",
    )
    .unwrap();

    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "attach-owner", [201u8; 32]).await;
    let guild_body = json!({ "name": "Attachment Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;
    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "channel_update", 1_500).await;

    let boundary = "----discool-attachment-boundary";
    let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x01, 0x02];
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"pixel.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&png_bytes);
    body.extend_from_slice(
        format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"content\"\r\n\r\nHello <b>file</b>")
            .as_bytes(),
    );
    body.extend_from_slice(
        format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"client_nonce\"\r\n\r\nnonce-upload-1")
            .as_bytes(),
    );
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let upload_path = format!("/api/v1/guilds/{guild_slug}/channels/general/messages/attachments");
    let upload_res =
        http_post_multipart_with_bearer(&addr, &upload_path, boundary, &body, &owner_token).await;
    assert_eq!(response_status(&upload_res), 201);
    let upload_payload: serde_json::Value =
        serde_json::from_str(response_body(&upload_res)).unwrap();
    assert_eq!(
        upload_payload["data"]["content"],
        json!("Hello <b>file</b>")
    );
    assert_eq!(
        upload_payload["data"]["client_nonce"],
        json!("nonce-upload-1")
    );
    let attachments = upload_payload["data"]["attachments"]
        .as_array()
        .expect("expected attachments array");
    assert_eq!(attachments.len(), 1);
    let embeds = upload_payload["data"]["embeds"]
        .as_array()
        .expect("expected embeds array");
    assert!(embeds.is_empty());
    let attachment = &attachments[0];
    let attachment_id = attachment["id"].as_str().unwrap().to_string();
    let attachment_url = attachment["url"].as_str().unwrap().to_string();
    assert_eq!(attachment["mime_type"], json!("image/png"));
    assert_eq!(attachment["original_filename"], json!("pixel.png"));
    assert_eq!(attachment["is_image"], json!(true));

    let ws_event = websocket_read_json_with_op(&mut owner_stream, "message_create", 1_500)
        .await
        .expect("expected message_create after upload");
    assert_eq!(ws_event["d"]["id"], upload_payload["data"]["id"]);
    assert_eq!(
        ws_event["d"]["attachments"][0]["id"],
        json!(attachment_id.as_str())
    );
    let ws_embeds = ws_event["d"]["embeds"]
        .as_array()
        .expect("expected embeds array on websocket payload");
    assert!(ws_embeds.is_empty());

    let download_res = http_get_bytes_with_bearer(&addr, &attachment_url, &owner_token).await;
    let (header, downloaded_body) = response_header_and_body_bytes(&download_res);
    assert_eq!(response_status(&header), 200);
    let content_type = response_header(&header, "content-type").unwrap_or_default();
    assert!(content_type.starts_with("image/png"));
    let content_disposition = response_header(&header, "content-disposition").unwrap_or_default();
    assert!(
        content_disposition.contains("pixel.png"),
        "unexpected content-disposition: {content_disposition}"
    );
    assert_eq!(downloaded_body, png_bytes.as_slice());
}

#[tokio::test]
async fn message_attachment_upload_rejects_without_attach_files_permission() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "attach-owner-perm", [211u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "attach-member-perm", [212u8; 32]).await;
    let guild_body = json!({ "name": "Attachment Permission Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild["data"]["id"].as_str().unwrap().to_string();

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let member_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("attach-member-perm")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
         VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&member_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();
    let default_role_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM roles WHERE guild_id = ?1 AND is_default = 1 LIMIT 1",
    )
    .bind(&guild_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let channel_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM channels WHERE guild_id = ?1 AND slug = ?2 LIMIT 1",
    )
    .bind(&guild_id)
    .bind("general")
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO channel_permission_overrides (channel_id, role_id, allow_bitflag, deny_bitflag)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(&channel_id)
    .bind(&default_role_id)
    .bind(0_i64)
    .bind(512_i64)
    .execute(&pool)
    .await
    .unwrap();

    let boundary = "----discool-attachment-perm";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"blocked.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let upload_path = format!("/api/v1/guilds/{guild_slug}/channels/general/messages/attachments");
    let upload_res =
        http_post_multipart_with_bearer(&addr, &upload_path, boundary, &body, &member_token).await;
    assert_eq!(response_status(&upload_res), 403);
    let payload: serde_json::Value = serde_json::from_str(response_body(&upload_res)).unwrap();
    assert_eq!(payload["error"]["code"], json!("FORBIDDEN"));
}

#[tokio::test]
async fn message_attachment_upload_rejects_mime_mismatch_and_oversized_payload() {
    use serde_json::json;
    use std::io::Write;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let cfg_path = dir.join("config.toml");
    write_server_config(&cfg_path, "127.0.0.1", port, None);
    let mut cfg = fs::OpenOptions::new().append(true).open(&cfg_path).unwrap();
    cfg.write_all(b"\n[attachments]\nmax_size_bytes = 12\n")
        .unwrap();
    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "attach-owner-validate", [221u8; 32]).await;
    let guild_body = json!({ "name": "Attachment Validation Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();

    let mismatch_boundary = "----discool-attachment-mismatch";
    let mut mismatch_body = Vec::new();
    mismatch_body.extend_from_slice(
        format!(
            "--{mismatch_boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"mismatch.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    mismatch_body.extend_from_slice(b"%PDF-1.7");
    mismatch_body.extend_from_slice(format!("\r\n--{mismatch_boundary}--\r\n").as_bytes());
    let upload_path = format!("/api/v1/guilds/{guild_slug}/channels/general/messages/attachments");
    let mismatch_res = http_post_multipart_with_bearer(
        &addr,
        &upload_path,
        mismatch_boundary,
        &mismatch_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&mismatch_res), 422);
    let mismatch_payload: serde_json::Value =
        serde_json::from_str(response_body(&mismatch_res)).unwrap();
    assert_eq!(mismatch_payload["error"]["code"], json!("VALIDATION_ERROR"));

    let oversized_boundary = "----discool-attachment-oversized";
    let mut oversized_body = Vec::new();
    oversized_body.extend_from_slice(
        format!(
            "--{oversized_boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"large.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    oversized_body.extend_from_slice(&[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4, 5, 6,
    ]);
    oversized_body.extend_from_slice(format!("\r\n--{oversized_boundary}--\r\n").as_bytes());
    let oversized_res = http_post_multipart_with_bearer(
        &addr,
        &upload_path,
        oversized_boundary,
        &oversized_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&oversized_res), 422);
    let oversized_payload: serde_json::Value =
        serde_json::from_str(response_body(&oversized_res)).unwrap();
    assert_eq!(
        oversized_payload["error"]["code"],
        json!("VALIDATION_ERROR")
    );
}

#[tokio::test]
async fn websocket_authenticated_upgrade_emits_hello_envelope() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;
    let token = register_and_authenticate(&addr, "ws-hello", [64u8; 32]).await;

    let (mut stream, response) = websocket_connect(&addr, "/ws", Some(&token)).await;
    assert_eq!(response_status(&response), 101);

    let hello = websocket_read_json_with_op(&mut stream, "hello", 5_000)
        .await
        .expect("expected hello websocket event");
    assert_eq!(hello["d"]["protocol_version"], json!("1"));
    assert_eq!(hello["d"]["resume_supported"], json!(true));
    assert!(hello["d"]["connection_id"].as_str().is_some());
    assert!(hello["d"]["session_id"].as_str().is_some());
    assert!(hello["d"]["supported_events"].is_array());
    assert!(hello["s"].as_u64().unwrap_or_default() >= 1);
}

#[tokio::test]
async fn websocket_invalid_client_operation_returns_protocol_error() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;
    let token = register_and_authenticate(&addr, "ws-invalid-op", [65u8; 32]).await;

    let (mut stream, response) = websocket_connect(&addr, "/ws", Some(&token)).await;
    assert_eq!(response_status(&response), 101);
    let _ = websocket_read_json_with_op(&mut stream, "hello", 1_500).await;

    websocket_send_text_frame(&mut stream, r#"{"op":"typing_start","d":{}}"#).await;

    let error_event = websocket_read_json_with_op(&mut stream, "error", 1_500)
        .await
        .expect("expected websocket error event");
    assert_eq!(error_event["d"]["code"], json!("VALIDATION_ERROR"));
    assert_eq!(error_event["d"]["details"]["op"], json!("typing_start"));
}

#[tokio::test]
async fn websocket_voice_join_emits_offer_and_candidate_and_rejects_invalid_answer_sdp() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "voice-join-owner", [201u8; 32]).await;
    let guild_body = json!({ "name": "Voice Join Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let create_voice_channel = json!({
        "name": "Voice Room",
        "channel_type": "voice",
    })
    .to_string();
    let create_voice_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels"),
        &create_voice_channel,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&create_voice_res), 201);
    let voice_json: serde_json::Value =
        serde_json::from_str(response_body(&create_voice_res)).unwrap();
    let voice_slug = voice_json["data"]["slug"].as_str().unwrap().to_string();

    let (mut stream, response) = websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&response), 101);
    let _ = websocket_read_json_with_op(&mut stream, "hello", 1_500).await;
    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;

    let connecting = websocket_read_json_with_op(&mut stream, "voice_connection_state", 1_500)
        .await
        .expect("voice join should emit connecting state");
    assert_eq!(connecting["d"]["state"], json!("connecting"));
    assert_eq!(connecting["d"]["guild_slug"], json!(guild_slug.as_str()));
    assert_eq!(connecting["d"]["channel_slug"], json!(voice_slug.as_str()));

    let offer = websocket_read_json_with_op(&mut stream, "voice_offer", 1_500)
        .await
        .expect("voice join should emit server offer");
    assert_eq!(offer["d"]["sdp_type"], json!("offer"));
    assert!(
        offer["d"]["sdp"]
            .as_str()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false),
        "voice offer sdp should not be empty"
    );

    // Candidates trickle in on their own, before or after the snapshot.
    let mut candidate = None;
    let mut snapshot = None;
    while candidate.is_none() || snapshot.is_none() {
        let event = websocket_read_json_with_any_op(
            &mut stream,
            &["voice_ice_candidate", "voice_state_update"],
            1_500,
        )
        .await
        .expect("voice join should emit an ICE candidate and a participant snapshot");
        if event["op"] == "voice_ice_candidate" {
            candidate = Some(event);
        } else {
            snapshot = Some(event);
        }
    }

    let candidate = candidate.unwrap();
    assert!(
        candidate["d"]["candidate"]
            .as_str()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false),
        "voice candidate should not be empty"
    );

    let snapshot = snapshot.unwrap();
    assert_eq!(snapshot["d"]["guild_slug"], json!(guild_slug.as_str()));
    assert_eq!(snapshot["d"]["channel_slug"], json!(voice_slug.as_str()));
    assert_eq!(snapshot["d"]["participant_count"], json!(1));
    assert_eq!(
        snapshot["d"]["participants"][0]["username"],
        json!("voice-join-owner")
    );
    assert_eq!(snapshot["d"]["participants"][0]["is_muted"], json!(false));
    assert_eq!(
        snapshot["d"]["participants"][0]["is_deafened"],
        json!(false)
    );
    assert_eq!(
        snapshot["d"]["participants"][0]["is_speaking"],
        json!(false)
    );

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_state_update",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
                "is_muted": true,
                "is_deafened": true,
                "is_speaking": true,
            }
        })
        .to_string(),
    )
    .await;

    let updated_snapshot = websocket_read_json_with_op(&mut stream, "voice_state_update", 1_500)
        .await
        .expect("voice state updates should rebroadcast participant snapshot");
    assert_eq!(updated_snapshot["d"]["participant_count"], json!(1));
    assert_eq!(
        updated_snapshot["d"]["participants"][0]["is_muted"],
        json!(true)
    );
    assert_eq!(
        updated_snapshot["d"]["participants"][0]["is_deafened"],
        json!(true)
    );
    assert_eq!(
        updated_snapshot["d"]["participants"][0]["is_speaking"],
        json!(false)
    );

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_answer",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
                "sdp": "v=0\r\no=- 0 2 IN IP4 127.0.0.1\r\ns=Discool Answer\r\nt=0 0\r\n",
                "sdp_type": "answer",
            }
        })
        .to_string(),
    )
    .await;

    let answer_error = websocket_read_json_with_op(&mut stream, "error", 1_500)
        .await
        .expect("invalid voice answer SDP should return error");
    assert_eq!(answer_error["d"]["code"], json!("VALIDATION_ERROR"));
}

#[tokio::test]
async fn websocket_voice_switch_rebroadcasts_leave_and_join_snapshots() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "voice-switch-owner", [203u8; 32]).await;
    let guild_body = json!({ "name": "Voice Switch Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let create_voice_a = json!({
        "name": "Voice A",
        "channel_type": "voice",
    })
    .to_string();
    let create_voice_a_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels"),
        &create_voice_a,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&create_voice_a_res), 201);
    let voice_a_json: serde_json::Value =
        serde_json::from_str(response_body(&create_voice_a_res)).unwrap();
    let voice_a_slug = voice_a_json["data"]["slug"].as_str().unwrap().to_string();

    let create_voice_b = json!({
        "name": "Voice B",
        "channel_type": "voice",
    })
    .to_string();
    let create_voice_b_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels"),
        &create_voice_b,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&create_voice_b_res), 201);
    let voice_b_json: serde_json::Value =
        serde_json::from_str(response_body(&create_voice_b_res)).unwrap();
    let voice_b_slug = voice_b_json["data"]["slug"].as_str().unwrap().to_string();

    let (mut stream, response) = websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&response), 101);
    let _ = websocket_read_json_with_op(&mut stream, "hello", 1_500).await;
    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_a_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_a_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut stream, "voice_connection_state", 1_500).await;
    let _ = websocket_read_json_with_op(&mut stream, "voice_offer", 1_500).await;
    let first_snapshot = websocket_read_json_with_op(&mut stream, "voice_state_update", 1_500)
        .await
        .expect("first voice join should emit participant snapshot");
    assert_eq!(
        first_snapshot["d"]["channel_slug"],
        json!(voice_a_slug.as_str())
    );
    assert_eq!(first_snapshot["d"]["participant_count"], json!(1));

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_b_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;

    let switched_connecting =
        websocket_read_json_with_op(&mut stream, "voice_connection_state", 1_500)
            .await
            .expect("voice switch should emit connecting state for target channel");
    assert_eq!(
        switched_connecting["d"]["channel_slug"],
        json!(voice_b_slug.as_str())
    );
    let switched_offer = websocket_read_json_with_op(&mut stream, "voice_offer", 1_500)
        .await
        .expect("voice switch should emit target offer");
    assert_eq!(switched_offer["d"]["sdp_type"], json!("offer"));

    // Candidates trickle in on their own, before, between or after the snapshots.
    let mut switched_candidate = None;
    let mut voice_a_count: Option<u64> = None;
    let mut voice_b_count: Option<u64> = None;
    while switched_candidate.is_none() || voice_a_count.is_none() || voice_b_count.is_none() {
        let event = websocket_read_json_with_any_op(
            &mut stream,
            &["voice_ice_candidate", "voice_state_update"],
            1_500,
        )
        .await
        .expect("voice switch should emit a target ICE candidate and rebroadcast snapshots");
        let channel_slug = event["d"]["channel_slug"].as_str().unwrap_or_default();
        if event["op"] == "voice_ice_candidate" {
            // The channel left behind may still have had a candidate on its way.
            if channel_slug == voice_b_slug {
                switched_candidate = Some(event);
            }
            continue;
        }
        let participant_count = event["d"]["participant_count"].as_u64().unwrap_or_default();
        if channel_slug == voice_a_slug {
            voice_a_count = Some(participant_count);
        }
        if channel_slug == voice_b_slug {
            voice_b_count = Some(participant_count);
        }
    }
    assert!(
        switched_candidate.unwrap()["d"]["candidate"]
            .as_str()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false),
        "switch voice candidate should not be empty"
    );
    assert_eq!(
        voice_a_count,
        Some(0),
        "previous channel should be rebroadcast with zero participants after switch"
    );
    assert_eq!(
        voice_b_count,
        Some(1),
        "target channel should be rebroadcast with one participant after switch"
    );
}

#[tokio::test]
async fn websocket_voice_rejoin_rebroadcasts_leave_and_join_snapshots() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "voice-rejoin-owner", [204u8; 32]).await;
    let guild_body = json!({ "name": "Voice Rejoin Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let create_voice_channel = json!({
        "name": "Voice Rejoin",
        "channel_type": "voice",
    })
    .to_string();
    let create_voice_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels"),
        &create_voice_channel,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&create_voice_res), 201);
    let voice_json: serde_json::Value =
        serde_json::from_str(response_body(&create_voice_res)).unwrap();
    let voice_slug = voice_json["data"]["slug"].as_str().unwrap().to_string();

    let (mut stream, response) = websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&response), 101);
    let _ = websocket_read_json_with_op(&mut stream, "hello", 1_500).await;
    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut stream, "voice_connection_state", 1_500).await;
    let _ = websocket_read_json_with_op(&mut stream, "voice_offer", 1_500).await;
    let joined_snapshot = websocket_read_json_with_op(&mut stream, "voice_state_update", 1_500)
        .await
        .expect("voice join should emit participant snapshot");
    assert_eq!(joined_snapshot["d"]["participant_count"], json!(1));

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_leave",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;

    let disconnected = websocket_read_json_with_op(&mut stream, "voice_connection_state", 1_500)
        .await
        .expect("voice leave should emit disconnected state");
    assert_eq!(disconnected["d"]["state"], json!("disconnected"));
    assert_eq!(
        disconnected["d"]["channel_slug"],
        json!(voice_slug.as_str())
    );

    let left_snapshot = websocket_read_json_with_op(&mut stream, "voice_state_update", 1_500)
        .await
        .expect("voice leave should rebroadcast empty participant snapshot");
    assert_eq!(
        left_snapshot["d"]["channel_slug"],
        json!(voice_slug.as_str())
    );
    assert_eq!(left_snapshot["d"]["participant_count"], json!(0));

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;

    let reconnecting = websocket_read_json_with_op(&mut stream, "voice_connection_state", 1_500)
        .await
        .expect("voice rejoin should emit connecting state");
    assert_eq!(reconnecting["d"]["state"], json!("connecting"));
    assert_eq!(
        reconnecting["d"]["channel_slug"],
        json!(voice_slug.as_str())
    );

    let _ = websocket_read_json_with_op(&mut stream, "voice_offer", 1_500).await;
    let rejoin_snapshot = websocket_read_json_with_op(&mut stream, "voice_state_update", 1_500)
        .await
        .expect("voice rejoin should rebroadcast participant snapshot");
    assert_eq!(
        rejoin_snapshot["d"]["channel_slug"],
        json!(voice_slug.as_str())
    );
    assert_eq!(rejoin_snapshot["d"]["participant_count"], json!(1));
}

#[tokio::test]
async fn websocket_voice_participants_receive_snapshots_without_guild_subscription() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let token = register_and_authenticate(&addr, "voice-away-owner", [209u8; 32]).await;
    let guild_body = json!({ "name": "Voice Away Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let voice_body = json!({ "name": "Away Room", "channel_type": "voice" }).to_string();
    let voice_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels"),
        &voice_body,
        &token,
    )
    .await;
    assert_eq!(response_status(&voice_res), 201);
    let voice_json: serde_json::Value = serde_json::from_str(response_body(&voice_res)).unwrap();
    let voice_slug = voice_json["data"]["slug"].as_str().unwrap().to_string();

    let (mut stream, response) = websocket_connect(&addr, "/ws", Some(&token)).await;
    assert_eq!(response_status(&response), 101);
    let _ = websocket_read_json_with_op(&mut stream, "hello", 1_500).await;

    // No c_subscribe: the client rejoined the call while showing a DM.
    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;

    let snapshot = websocket_read_json_with_op(&mut stream, "voice_state_update", 1_500)
        .await
        .expect("participants should receive snapshots of their own call");
    assert_eq!(snapshot["d"]["channel_slug"], json!(voice_slug.as_str()));
    assert_eq!(snapshot["d"]["participant_count"], json!(1));
}

#[tokio::test]
async fn voice_sessions_survive_guild_and_channel_renames_until_access_is_revoked() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "voice-kick-owner", [205u8; 32]).await;
    let target_token = register_and_authenticate(&addr, "voice-kick-target", [206u8; 32]).await;

    let target_profile =
        http_response_with_bearer(&addr, "/api/v1/users/me/profile", &target_token).await;
    assert_eq!(response_status(&target_profile), 200);
    let target_profile_json: serde_json::Value =
        serde_json::from_str(response_body(&target_profile)).unwrap();
    let target_user_id = target_profile_json["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let guild_body = json!({ "name": "Voice Kick Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let invite_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &json!({ "type": "reusable" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&invite_res), 201);
    let invite_json: serde_json::Value = serde_json::from_str(response_body(&invite_res)).unwrap();
    let invite_code = invite_json["data"]["code"].as_str().unwrap().to_string();

    let join_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &target_token,
    )
    .await;
    assert_eq!(response_status(&join_res), 200);

    let create_voice_channel = json!({
        "name": "Kick Room",
        "channel_type": "voice",
    })
    .to_string();
    let create_voice_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels"),
        &create_voice_channel,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&create_voice_res), 201);
    let voice_json: serde_json::Value =
        serde_json::from_str(response_body(&create_voice_res)).unwrap();
    let voice_slug = voice_json["data"]["slug"].as_str().unwrap().to_string();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;

    let (mut target_stream, target_response) =
        websocket_connect(&addr, "/ws", Some(&target_token)).await;
    assert_eq!(response_status(&target_response), 101);
    let _ = websocket_read_json_with_op(&mut target_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut target_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut target_stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "voice_connection_state", 1_500).await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "voice_offer", 1_500).await;
    let owner_join_snapshot =
        websocket_read_json_with_op(&mut owner_stream, "voice_state_update", 1_500)
            .await
            .expect("owner voice join should emit participant snapshot");
    assert_eq!(owner_join_snapshot["d"]["participant_count"], json!(1));

    websocket_send_text_frame(
        &mut target_stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut target_stream, "voice_connection_state", 1_500).await;
    let _ = websocket_read_json_with_op(&mut target_stream, "voice_offer", 1_500).await;
    let target_join_snapshot =
        websocket_read_json_with_op(&mut target_stream, "voice_state_update", 1_500)
            .await
            .expect("target voice join should emit participant snapshot");
    assert_eq!(target_join_snapshot["d"]["participant_count"], json!(2));
    let _ = websocket_read_json_with_op(&mut owner_stream, "voice_state_update", 1_500).await;

    let voice_kick_body = json!({
        "target_user_id": target_user_id.as_str(),
        "channel_slug": voice_slug.as_str(),
        "reason": "disruptive behavior",
    })
    .to_string();
    let voice_kick_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/moderation/voice-kicks"),
        &voice_kick_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&voice_kick_res), 201);
    let voice_kick_json: serde_json::Value =
        serde_json::from_str(response_body(&voice_kick_res)).unwrap();
    assert_eq!(
        voice_kick_json["data"]["target_user_id"],
        json!(target_user_id)
    );
    assert_eq!(
        voice_kick_json["data"]["channel_slug"],
        json!(voice_slug.as_str())
    );
    assert_eq!(
        voice_kick_json["data"]["reason"],
        json!("disruptive behavior")
    );

    let disconnected =
        websocket_read_json_with_op(&mut target_stream, "voice_connection_state", 1_500)
            .await
            .expect("target should receive disconnected state after voice kick");
    assert_eq!(disconnected["d"]["state"], json!("disconnected"));
    assert_eq!(disconnected["d"]["reason"], json!("kicked"));
    assert_eq!(
        disconnected["d"]["channel_slug"],
        json!(voice_slug.as_str())
    );

    let post_kick_snapshot =
        websocket_read_json_with_op(&mut target_stream, "voice_state_update", 1_500)
            .await
            .expect("voice kick should rebroadcast participant snapshot");
    assert_eq!(post_kick_snapshot["d"]["participant_count"], json!(1));
    websocket_read_json_with_op(&mut owner_stream, "voice_state_update", 1_500)
        .await
        .expect("owner sees the voice kick");

    let target_guilds = http_response_with_bearer(&addr, "/api/v1/guilds", &target_token).await;
    assert_eq!(response_status(&target_guilds), 200);
    let target_guilds_json: serde_json::Value =
        serde_json::from_str(response_body(&target_guilds)).unwrap();
    assert!(
        target_guilds_json["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["slug"] == json!(guild_slug.as_str()))
    );

    websocket_send_text_frame(
        &mut target_stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": voice_slug.as_str(),
            }
        })
        .to_string(),
    )
    .await;
    let reconnecting =
        websocket_read_json_with_op(&mut target_stream, "voice_connection_state", 1_500)
            .await
            .expect("kicked user should be able to rejoin voice");
    assert_eq!(reconnecting["d"]["state"], json!("connecting"));
    let _ = websocket_read_json_with_op(&mut target_stream, "voice_offer", 1_500).await;
    let rejoin_snapshot =
        websocket_read_json_with_op(&mut target_stream, "voice_state_update", 1_500)
            .await
            .expect("rejoin should publish updated participant snapshot");
    assert_eq!(rejoin_snapshot["d"]["participant_count"], json!(2));
    websocket_read_json_with_op(&mut owner_stream, "voice_state_update", 1_500)
        .await
        .expect("owner sees the target rejoin");

    let channels_path = format!("/api/v1/guilds/{guild_slug}/channels");
    let renamed = http_patch_with_bearer(
        &addr,
        &format!("{channels_path}/{voice_slug}"),
        &json!({"name": "Renamed Voice Room"}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&renamed), 200);
    let renamed: serde_json::Value = serde_json::from_str(response_body(&renamed)).unwrap();
    let renamed_slug = renamed["data"]["slug"].as_str().unwrap();
    assert_ne!(renamed_slug, voice_slug);
    assert_eq!(renamed["data"]["id"], voice_json["data"]["id"]);

    let renamed_guild = http_patch_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}"),
        &json!({"name": "Renamed Voice Guild"}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&renamed_guild), 200);
    let renamed_guild: serde_json::Value =
        serde_json::from_str(response_body(&renamed_guild)).unwrap();
    let renamed_guild_slug = renamed_guild["data"]["slug"].as_str().unwrap();
    assert_ne!(renamed_guild_slug, guild_slug);
    assert_eq!(renamed_guild["data"]["id"], guild_json["data"]["id"]);

    let roles_path = format!("/api/v1/guilds/{renamed_guild_slug}/roles");
    let role = http_post_with_bearer(
        &addr,
        &roles_path,
        &json!({"name": "Unassigned Role", "color": "#3366ff"}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&role), 201);
    let role: serde_json::Value = serde_json::from_str(response_body(&role)).unwrap();
    let role_id = role["data"]["id"].as_str().unwrap();
    let res = http_patch_with_bearer(
        &addr,
        &format!("{roles_path}/{role_id}"),
        &json!({"permissions_bitflag": discool_server::permissions::SEND_MESSAGES}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);

    websocket_send_text_frame(
        &mut target_stream,
        &json!({
            "op": "c_voice_state_update",
            "d": {
                "guild_slug": guild_slug,
                "channel_slug": voice_slug,
                "is_muted": false,
                "is_deafened": false,
                "is_speaking": true,
            }
        })
        .to_string(),
    )
    .await;
    let state = websocket_read_json_with_any_op(
        &mut target_stream,
        &["voice_state_update", "voice_connection_state", "error"],
        1_500,
    )
    .await
    .expect("the existing session should still publish updates after a rename and role edit");
    assert_eq!(state["op"], "voice_state_update", "{state}");
    assert_eq!(state["d"]["guild_slug"], guild_slug);
    assert_eq!(state["d"]["channel_slug"], voice_slug);
    assert_eq!(state["d"]["participant_count"], 2);

    // The owner reloads the channel list and rejoins with the new slug. Both
    // sessions should continue to share a roster.
    let speaking = websocket_read_json_with_op(&mut owner_stream, "voice_state_update", 1_500)
        .await
        .expect("owner sees the existing participant's voice update after the rename");
    assert_eq!(speaking["d"]["participant_count"], 2);
    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_voice_join",
            "d": {"guild_slug": renamed_guild_slug, "channel_slug": renamed_slug},
        })
        .to_string(),
    )
    .await;
    let shared_roster = websocket_read_json_with_op(&mut owner_stream, "voice_state_update", 1_500)
        .await
        .expect("joining by the renamed slug should include existing participants");
    assert_eq!(shared_roster["d"]["guild_slug"], renamed_guild_slug);
    assert_eq!(shared_roster["d"]["channel_slug"], renamed_slug);
    assert_eq!(shared_roster["d"]["participant_count"], 2);

    websocket_send_text_frame(
        &mut target_stream,
        &json!({
            "op": "c_subscribe",
            "d": {"guild_slug": renamed_guild_slug, "channel_slug": "general"},
        })
        .to_string(),
    )
    .await;
    websocket_read_json_with_op(&mut target_stream, "channel_update", 1_500)
        .await
        .expect("target subscribes to the renamed guild without rejoining voice");

    let roles_res = http_get_with_bearer(&addr, &roles_path, &owner_token).await;
    assert_eq!(response_status(&roles_res), 200);
    let roles: serde_json::Value = serde_json::from_str(response_body(&roles_res)).unwrap();
    let everyone_id = roles["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|role| role["is_default"] == true)
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let overrides_path = format!(
        "/api/v1/guilds/{renamed_guild_slug}/channels/{renamed_slug}/permission-overrides/{everyone_id}"
    );
    let deny_view = json!({
        "allow_bitflag": 0,
        "deny_bitflag": discool_server::permissions::VIEW_CHANNEL,
    });
    let res =
        http_put_with_bearer(&addr, &overrides_path, &deny_view.to_string(), &owner_token).await;
    assert_eq!(response_status(&res), 200);

    let disconnected =
        websocket_read_json_with_op(&mut target_stream, "voice_connection_state", 1_500)
            .await
            .expect("losing VIEW_CHANNEL should disconnect the participant");
    assert_eq!(disconnected["d"]["state"], "disconnected");
    assert_eq!(disconnected["d"]["reason"], "kicked");
    assert_eq!(disconnected["d"]["guild_slug"], guild_slug);
    assert_eq!(disconnected["d"]["channel_slug"], voice_slug);
    let remaining_roster =
        websocket_read_json_with_op(&mut owner_stream, "voice_state_update", 1_500)
            .await
            .expect("the renamed channel roster should remove the disconnected participant");
    assert_eq!(remaining_roster["d"]["channel_slug"], renamed_slug);
    assert_eq!(remaining_roster["d"]["participant_count"], 1);
    assert!(
        websocket_read_json_with_op(&mut target_stream, "voice_state_update", 250)
            .await
            .is_none(),
        "a guild subscriber who lost VIEW_CHANNEL should stop receiving voice snapshots"
    );
}

#[tokio::test]
async fn channel_changes_notify_members_and_deletions_end_voice_sessions() {
    use serde_json::{Value, json};

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "channel-delete-owner", [213; 32]).await;
    let member_token = register_and_authenticate(&addr, "channel-delete-member", [214; 32]).await;
    let outsider_token =
        register_and_authenticate(&addr, "channel-delete-outsider", [215; 32]).await;
    let guild_path = "/api/v1/guilds/channel-deletion";
    let res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &json!({"name": "Channel Deletion"}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 201);
    let res = http_post_with_bearer(
        &addr,
        &format!("{guild_path}/invites"),
        &json!({"type": "reusable"}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 201);
    let invite: Value = serde_json::from_str(response_body(&res)).unwrap();
    let code = invite["data"]["code"].as_str().unwrap();
    let res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);

    // Neither connection subscribes to this guild's channel list.
    let (mut member, res) = websocket_connect(&addr, "/ws", Some(&member_token)).await;
    assert_eq!(response_status(&res), 101);
    let (mut outsider, res) = websocket_connect(&addr, "/ws", Some(&outsider_token)).await;
    assert_eq!(response_status(&res), 101);
    let room = json!({"name": "Voice Room", "channel_type": "voice"}).to_string();
    let channels_path = format!("{guild_path}/channels");
    let channels_changed = json!({"guild_slug": "channel-deletion", "event": "channels_changed"});
    let join_voice = json!({
        "op": "c_voice_join",
        "d": {"guild_slug": "channel-deletion", "channel_slug": "voice-room"}
    })
    .to_string();
    let voice_update = json!({
        "op": "c_voice_state_update",
        "d": {
            "guild_slug": "channel-deletion", "channel_slug": "voice-room",
            "is_muted": false, "is_deafened": false, "is_speaking": true
        }
    })
    .to_string();
    let disconnected = json!({
        "guild_slug": "channel-deletion", "channel_slug": "voice-room",
        "state": "disconnected", "reason": "channel_deleted"
    });

    let res = http_post_with_bearer(&addr, &channels_path, &room, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let created = websocket_read_json_with_op(&mut member, "guild_update", 1_500)
        .await
        .unwrap();
    assert_eq!(created["d"], channels_changed);
    websocket_send_text_frame(&mut member, &join_voice).await;
    let joined = websocket_read_json_with_op(&mut member, "voice_state_update", 1_500)
        .await
        .unwrap();
    assert_eq!(joined["d"]["participant_count"], 1);

    let res = http_patch_with_bearer(
        &addr,
        &format!("{channels_path}/voice-room"),
        &json!({"name": "Renamed Voice Room"}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 200);
    let renamed = websocket_read_json_with_op(&mut member, "guild_update", 1_500)
        .await
        .unwrap();
    assert_eq!(renamed["d"], channels_changed);

    let res = http_delete_with_bearer(
        &addr,
        &format!("{channels_path}/renamed-voice-room"),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 200, "{res}");
    let evicted = websocket_read_json_with_op(&mut member, "voice_connection_state", 1_500)
        .await
        .unwrap();
    assert_eq!(evicted["d"], disconnected);
    let deleted = websocket_read_json_with_op(&mut member, "guild_update", 1_500)
        .await
        .unwrap();
    assert_eq!(deleted["d"], channels_changed);

    // The old signaling context must fail even when the slug is reused.
    let res = http_post_with_bearer(&addr, &channels_path, &room, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    websocket_read_json_with_op(&mut member, "guild_update", 1_500)
        .await
        .unwrap();
    websocket_send_text_frame(&mut member, &voice_update).await;
    let error = websocket_read_json_with_op(&mut member, "error", 1_500)
        .await
        .unwrap();
    assert_eq!(error["d"]["code"], "VALIDATION_ERROR");
    assert!(
        error["d"]["message"]
            .as_str()
            .unwrap()
            .contains("Voice session not found")
    );

    websocket_send_text_frame(&mut member, &join_voice).await;
    let joined = websocket_read_json_with_op(&mut member, "voice_state_update", 1_500)
        .await
        .unwrap();
    assert_eq!(joined["d"]["participant_count"], 1);
    let res = http_delete_with_bearer(&addr, guild_path, &owner_token).await;
    assert_eq!(response_status(&res), 204);
    let evicted = websocket_read_json_with_op(&mut member, "voice_connection_state", 1_500)
        .await
        .unwrap();
    assert_eq!(evicted["d"], disconnected);
    let deleted = websocket_read_json_with_op(&mut member, "guild_update", 1_500)
        .await
        .unwrap();
    assert_eq!(
        deleted["d"],
        json!({"guild_slug": "channel-deletion", "event": "guild_deleted"})
    );
    websocket_send_text_frame(&mut member, &voice_update).await;
    let error = websocket_read_json_with_op(&mut member, "error", 1_500)
        .await
        .unwrap();
    assert!(
        error["d"]["message"]
            .as_str()
            .unwrap()
            .contains("Voice session not found")
    );

    assert!(
        websocket_read_json_with_op(&mut outsider, "guild_update", 250)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn guild_kicks_and_bans_end_voice_sessions_after_guild_renames() {
    use serde_json::{Value, json};

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "guild-voice-owner", [205; 32]).await;
    let target_token = register_and_authenticate(&addr, "guild-voice-target", [206; 32]).await;
    let res = http_get_with_bearer(&addr, "/api/v1/users/me/profile", &target_token).await;
    assert_eq!(response_status(&res), 200);
    let target: Value = serde_json::from_str(response_body(&res)).unwrap();
    let target_id = target["data"]["id"].as_str().unwrap();

    let res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &json!({"name": "Voice Moderation"}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 201);
    let guild: Value = serde_json::from_str(response_body(&res)).unwrap();
    let mut guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();
    let guild_path = format!("/api/v1/guilds/{guild_slug}");

    let res = http_post_with_bearer(
        &addr,
        &format!("{guild_path}/invites"),
        &json!({"type": "reusable"}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 201);
    let invite: Value = serde_json::from_str(response_body(&res)).unwrap();
    let code = invite["data"]["code"].as_str().unwrap();

    let res = http_post_with_bearer(
        &addr,
        &format!("{guild_path}/channels"),
        &json!({"name": "Voice Room", "channel_type": "voice"}).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&res), 201);
    let channel: Value = serde_json::from_str(response_body(&res)).unwrap();
    let channel_slug = channel["data"]["slug"].as_str().unwrap();
    let join_voice = |slug: &str| {
        json!({
            "op": "c_voice_join",
            "d": {"guild_slug": slug, "channel_slug": channel_slug}
        })
        .to_string()
    };

    let (mut owner, res) = websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&res), 101);
    websocket_send_text_frame(&mut owner, &join_voice(&guild_slug)).await;
    websocket_read_json_with_op(&mut owner, "voice_state_update", 1_500)
        .await
        .expect("owner voice join");

    for (index, (action, via_report)) in [
        ("kick", false),
        ("kick", true),
        ("ban", false),
        ("ban", true),
    ]
    .into_iter()
    .enumerate()
    {
        let res = http_post_with_bearer(
            &addr,
            &format!("/api/v1/invites/{code}/join"),
            "{}",
            &target_token,
        )
        .await;
        assert_eq!(response_status(&res), 200, "{res}");

        let (mut target, res) = websocket_connect(&addr, "/ws", Some(&target_token)).await;
        assert_eq!(response_status(&res), 101);
        websocket_send_text_frame(
            &mut target,
            &json!({
                "op": "c_subscribe",
                "d": {"guild_slug": guild_slug, "channel_slug": "general"},
            })
            .to_string(),
        )
        .await;
        websocket_read_json_with_op(&mut target, "channel_update", 1_500)
            .await
            .expect("target guild subscription");
        websocket_send_text_frame(&mut target, &join_voice(&guild_slug)).await;
        let joined = websocket_read_json_with_op(&mut target, "voice_state_update", 1_500)
            .await
            .expect("target voice join");
        assert_eq!(joined["d"]["participant_count"], 2);
        websocket_read_json_with_op(&mut owner, "voice_state_update", 1_500)
            .await
            .expect("owner sees target join");

        let report_target = if via_report && action == "ban" {
            let message = json!({
                "op": "c_message_create",
                "d": {"guild_slug": guild_slug, "channel_slug": "general", "content": "Report this"},
            });
            websocket_send_text_frame(&mut target, &message.to_string()).await;
            let created = websocket_read_json_with_op(&mut target, "message_create", 1_500)
                .await
                .expect("target posts a reportable message");
            let message_id = created["d"]["id"].as_str().unwrap();
            format!("messages/{message_id}")
        } else {
            format!("users/{target_id}")
        };
        let renamed = http_patch_with_bearer(
            &addr,
            &format!("/api/v1/guilds/{guild_slug}"),
            &json!({"name": format!("Voice Moderation {}", index + 1)}).to_string(),
            &owner_token,
        )
        .await;
        assert_eq!(response_status(&renamed), 200);
        let renamed: Value = serde_json::from_str(response_body(&renamed)).unwrap();
        let old_guild_slug = guild_slug;
        guild_slug = renamed["data"]["slug"].as_str().unwrap().to_string();
        assert_ne!(old_guild_slug, guild_slug);
        let moderation_path = format!("/api/v1/guilds/{guild_slug}/moderation");

        let res = if via_report {
            let res = http_post_with_bearer(
                &addr,
                &format!("{moderation_path}/reports/{report_target}"),
                &json!({"reason": "disruptive behavior"}).to_string(),
                &owner_token,
            )
            .await;
            assert_eq!(response_status(&res), 201, "{res}");
            let report: Value = serde_json::from_str(response_body(&res)).unwrap();
            let report_id = report["data"]["id"].as_str().unwrap();
            http_post_with_bearer(
                &addr,
                &format!("{moderation_path}/reports/{report_id}/actions"),
                &json!({"action_type": action, "delete_message_window": "1h"}).to_string(),
                &owner_token,
            )
            .await
        } else {
            http_post_with_bearer(
                &addr,
                &format!("{moderation_path}/{action}s"),
                &json!({"target_user_id": target_id, "reason": "disruptive behavior",
                        "delete_message_window": "none"})
                .to_string(),
                &owner_token,
            )
            .await
        };
        if action == "ban" && via_report {
            // Deleting the reported message cascades to its report after the ban commits.
            assert!(matches!(response_status(&res), 200 | 409), "{res}");
        } else {
            assert_eq!(
                response_status(&res),
                if via_report { 200 } else { 201 },
                "{res}"
            );
        }

        let disconnected =
            websocket_read_json_with_op(&mut target, "voice_connection_state", 1_500)
                .await
                .unwrap_or_else(|| {
                    panic!("{action} (via report: {via_report}) should disconnect voice")
                });
        assert_eq!(disconnected["d"]["state"], "disconnected");
        assert_eq!(disconnected["d"]["reason"], "kicked");
        assert_eq!(disconnected["d"]["guild_slug"], old_guild_slug);
        assert_eq!(disconnected["d"]["channel_slug"], channel_slug);
        let snapshot = websocket_read_json_with_op(&mut owner, "voice_state_update", 1_500)
            .await
            .expect("remaining participant sees the updated roster");
        assert_eq!(snapshot["d"]["participant_count"], 1);
        assert_eq!(
            snapshot["d"]["participants"][0]["username"],
            "guild-voice-owner"
        );

        websocket_send_text_frame(
            &mut target,
            &json!({
                "op": "c_voice_state_update",
                "d": {"guild_slug": old_guild_slug, "channel_slug": channel_slug,
                      "is_muted": false, "is_deafened": false, "is_speaking": true},
            })
            .to_string(),
        )
        .await;
        let rejected = websocket_read_json_with_op(&mut target, "error", 1_500)
            .await
            .expect("the disconnected session must reject further updates");
        assert_eq!(rejected["d"]["code"], "VALIDATION_ERROR");
        assert!(
            rejected["d"]["message"]
                .as_str()
                .unwrap()
                .contains("Voice session not found")
        );

        websocket_send_text_frame(&mut target, &join_voice(&guild_slug)).await;
        let rejected = websocket_read_json_with_op(&mut target, "error", 1_500)
            .await
            .expect("the removed member must be denied a new session");
        assert_eq!(rejected["d"]["code"], "FORBIDDEN");

        if action == "ban" && !via_report {
            let ban: Value = serde_json::from_str(response_body(&res)).unwrap();
            let ban_id = ban["data"]["ban_id"].as_str().unwrap();
            let res = http_delete_with_bearer(
                &addr,
                &format!("{moderation_path}/bans/{ban_id}"),
                &owner_token,
            )
            .await;
            assert_eq!(response_status(&res), 200);
        }
    }
}

#[tokio::test]
async fn moderation_log_lists_real_actions_and_enforces_view_permission() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "modlog-owner", [207u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "modlog-member", [208u8; 32]).await;

    let member_profile =
        http_response_with_bearer(&addr, "/api/v1/users/me/profile", &member_token).await;
    assert_eq!(response_status(&member_profile), 200);
    let member_profile_json: serde_json::Value =
        serde_json::from_str(response_body(&member_profile)).unwrap();
    let member_user_id = member_profile_json["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let guild_body = json!({ "name": "Moderation Log Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let invite_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &json!({ "type": "reusable" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&invite_res), 201);
    let invite_json: serde_json::Value = serde_json::from_str(response_body(&invite_res)).unwrap();
    let invite_code = invite_json["data"]["code"].as_str().unwrap().to_string();

    let join_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&join_res), 200);

    let mute_body = json!({
        "target_user_id": member_user_id.as_str(),
        "reason": "audit trail seed",
        "duration_seconds": 3600,
    })
    .to_string();
    let mute_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/moderation/mutes"),
        &mute_body,
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&mute_res), 201);

    let owner_log = http_response_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/moderation/log?limit=10&order=desc"),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&owner_log), 200);
    let owner_log_json: serde_json::Value =
        serde_json::from_str(response_body(&owner_log)).unwrap();
    let entries = owner_log_json["data"].as_array().unwrap();
    assert!(!entries.is_empty());
    assert_eq!(entries[0]["action_type"], json!("mute"));
    assert_eq!(entries[0]["target_user_id"], json!(member_user_id.as_str()));
    assert_eq!(entries[0]["reason"], json!("audit trail seed"));
    assert!(owner_log_json.get("cursor").is_some());

    let member_log = http_response_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/moderation/log"),
        &member_token,
    )
    .await;
    assert_eq!(response_status(&member_log), 403);
}

#[tokio::test]
async fn moderation_user_message_history_lists_entries_and_enforces_permissions() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "modhist-owner", [224u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "modhist-member", [225u8; 32]).await;

    let guild_res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &json!({ "name": "Moderation History Guild" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let invite_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &json!({ "type": "reusable" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&invite_res), 201);
    let invite_json: serde_json::Value = serde_json::from_str(response_body(&invite_res)).unwrap();
    let invite_code = invite_json["data"]["code"].as_str().unwrap().to_string();

    let join_member = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&join_member), 200);

    let db_url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&db_url).await.unwrap();
    let guild_id = sqlx::query_scalar::<_, String>("SELECT id FROM guilds WHERE slug = ?1")
        .bind(&guild_slug)
        .fetch_one(&pool)
        .await
        .unwrap();
    let owner_user_id = user_id_by_username(&pool, "modhist-owner").await;
    let member_user_id = user_id_by_username(&pool, "modhist-member").await;
    let general_channel_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM channels WHERE guild_id = ?1 AND slug = ?2 LIMIT 1",
    )
    .bind(&guild_id)
    .bind("general")
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO channels (id, guild_id, slug, name, channel_type, position, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )
    .bind("history-random-channel")
    .bind(&guild_id)
    .bind("random")
    .bind("random")
    .bind("text")
    .bind(1_i64)
    .bind("2026-03-01T00:00:00Z")
    .bind("2026-03-01T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();

    for (id, channel_id, author_user_id, content, created_at) in [
        (
            "history-message-001",
            general_channel_id.as_str(),
            member_user_id.as_str(),
            "message one",
            "2026-03-01T00:00:01Z",
        ),
        (
            "history-message-002",
            "history-random-channel",
            member_user_id.as_str(),
            "message two",
            "2026-03-01T00:00:02Z",
        ),
        (
            "history-message-003",
            general_channel_id.as_str(),
            member_user_id.as_str(),
            "message three",
            "2026-03-01T00:00:03Z",
        ),
        (
            "history-message-soft-deleted",
            general_channel_id.as_str(),
            member_user_id.as_str(),
            "soft deleted",
            "2026-03-01T00:00:04Z",
        ),
        (
            "history-message-owner",
            general_channel_id.as_str(),
            owner_user_id.as_str(),
            "owner message",
            "2026-03-01T00:00:05Z",
        ),
    ] {
        sqlx::query(
            "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(id)
        .bind(&guild_id)
        .bind(channel_id)
        .bind(author_user_id)
        .bind(content)
        .bind(0_i64)
        .bind(created_at)
        .bind(created_at)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "UPDATE messages
         SET deleted_at = ?1,
             deleted_by_user_id = ?2,
             deleted_reason = ?3,
             updated_at = ?4
         WHERE id = ?5",
    )
    .bind("2026-03-01T00:00:06Z")
    .bind(owner_user_id.as_str())
    .bind("cleanup")
    .bind("2026-03-01T00:00:06Z")
    .bind("history-message-soft-deleted")
    .execute(&pool)
    .await
    .unwrap();

    let first_page = http_response_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/users/{}/messages?limit=2",
            member_user_id
        ),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&first_page), 200);
    let first_page_json: serde_json::Value =
        serde_json::from_str(response_body(&first_page)).unwrap();
    let first_entries = first_page_json["data"].as_array().unwrap();
    assert_eq!(first_entries.len(), 2);
    assert_eq!(first_entries[0]["id"], json!("history-message-003"));
    assert_eq!(first_entries[1]["id"], json!("history-message-002"));
    let cursor = first_page_json["cursor"].as_str().unwrap().to_string();

    let second_page = http_response_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/users/{}/messages?limit=2&cursor={}",
            member_user_id, cursor
        ),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&second_page), 200);
    let second_page_json: serde_json::Value =
        serde_json::from_str(response_body(&second_page)).unwrap();
    let second_entries = second_page_json["data"].as_array().unwrap();
    assert_eq!(second_entries.len(), 1);
    assert_eq!(second_entries[0]["id"], json!("history-message-001"));

    let filtered_page = http_response_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/users/{}/messages?channel_slug=random",
            member_user_id
        ),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&filtered_page), 200);
    let filtered_page_json: serde_json::Value =
        serde_json::from_str(response_body(&filtered_page)).unwrap();
    let filtered_entries = filtered_page_json["data"].as_array().unwrap();
    assert_eq!(filtered_entries.len(), 1);
    assert_eq!(filtered_entries[0]["id"], json!("history-message-002"));

    let forbidden = http_response_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/users/{}/messages",
            member_user_id
        ),
        &member_token,
    )
    .await;
    assert_eq!(response_status(&forbidden), 403);
}

#[tokio::test]
async fn moderation_message_delete_soft_deletes_broadcasts_and_enforces_permissions() {
    use serde_json::json;
    use std::io::Write;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    let cfg_path = dir.join("config.toml");
    write_server_config_with_db_url(&cfg_path, "127.0.0.1", port, None, "sqlite://./discool.db");
    let mut cfg = fs::OpenOptions::new().append(true).open(&cfg_path).unwrap();
    cfg.write_all(
        b"\n[attachments]\nupload_dir = \"./attachments-test\"\nmax_size_bytes = 1048576\n",
    )
    .unwrap();

    let mut server = spawn_server(&dir, |_| {});
    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "mod-msg-owner", [209u8; 32]).await;
    let target_token = register_and_authenticate(&addr, "mod-msg-target", [210u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "mod-msg-member", [211u8; 32]).await;

    let target_profile =
        http_response_with_bearer(&addr, "/api/v1/users/me/profile", &target_token).await;
    assert_eq!(response_status(&target_profile), 200);
    let target_profile_json: serde_json::Value =
        serde_json::from_str(response_body(&target_profile)).unwrap();
    let target_user_id = target_profile_json["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let guild_res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &json!({ "name": "Message Delete Guild" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let invite_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &json!({ "type": "reusable" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&invite_res), 201);
    let invite_json: serde_json::Value = serde_json::from_str(response_body(&invite_res)).unwrap();
    let invite_code = invite_json["data"]["code"].as_str().unwrap().to_string();

    let join_target = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &target_token,
    )
    .await;
    assert_eq!(response_status(&join_target), 200);
    let join_member = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&join_member), 200);

    let boundary = "----discool-moderated-delete-boundary";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"moderated.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x01, 0x02]);
    body.extend_from_slice(
        format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"content\"\r\n\r\nFlagged content")
            .as_bytes(),
    );
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let upload_path = format!("/api/v1/guilds/{guild_slug}/channels/general/messages/attachments");
    let upload_res =
        http_post_multipart_with_bearer(&addr, &upload_path, boundary, &body, &target_token).await;
    assert_eq!(response_status(&upload_res), 201);
    let upload_payload: serde_json::Value =
        serde_json::from_str(response_body(&upload_res)).unwrap();
    let message_id = upload_payload["data"]["id"].as_str().unwrap().to_string();
    let attachment_url = upload_payload["data"]["attachments"][0]["url"]
        .as_str()
        .unwrap()
        .to_string();

    let (mut owner_stream, owner_ws_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    let (mut target_stream, target_ws_response) =
        websocket_connect(&addr, "/ws", Some(&target_token)).await;
    assert_eq!(response_status(&owner_ws_response), 101);
    assert_eq!(response_status(&target_ws_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut target_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
            }
        })
        .to_string(),
    )
    .await;
    websocket_send_text_frame(
        &mut target_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "channel_update", 1_500).await;
    let _ = websocket_read_json_with_op(&mut target_stream, "channel_update", 1_500).await;

    let forbidden_delete = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/moderation/messages/{message_id}/delete"),
        &json!({
            "channel_slug": "general",
            "reason": "not allowed",
        })
        .to_string(),
        &member_token,
    )
    .await;
    assert_eq!(response_status(&forbidden_delete), 403);

    let delete_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/moderation/messages/{message_id}/delete"),
        &json!({
            "channel_slug": "general",
            "reason": "policy violation",
        })
        .to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&delete_res), 201);
    let delete_payload: serde_json::Value =
        serde_json::from_str(response_body(&delete_res)).unwrap();
    assert_eq!(
        delete_payload["data"]["message_id"],
        json!(message_id.as_str())
    );
    assert_eq!(delete_payload["data"]["reason"], json!("policy violation"));

    let owner_delete = websocket_read_json_with_op(&mut owner_stream, "message_delete", 1_500)
        .await
        .expect("owner should receive message_delete");
    let target_delete = websocket_read_json_with_op(&mut target_stream, "message_delete", 1_500)
        .await
        .expect("target should receive message_delete");
    assert_eq!(owner_delete["d"]["id"], json!(message_id.as_str()));
    assert_eq!(target_delete["d"]["id"], json!(message_id.as_str()));

    let history_res = http_response_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/channels/general/messages"),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&history_res), 200);
    let history_json: serde_json::Value =
        serde_json::from_str(response_body(&history_res)).unwrap();
    let history_messages = history_json["data"].as_array().unwrap();
    assert!(
        history_messages
            .iter()
            .all(|entry| entry["id"] != json!(message_id.as_str()))
    );

    let attachment_download =
        http_get_bytes_with_bearer(&addr, &attachment_url, &owner_token).await;
    let (attachment_download_header, _) = response_header_and_body_bytes(&attachment_download);
    assert_eq!(response_status(&attachment_download_header), 404);

    let db_url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&db_url).await.unwrap();
    let deleted_metadata = sqlx::query_as::<
        _,
        (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ),
    >(
        "SELECT deleted_at, deleted_by_user_id, deleted_reason, deleted_moderation_action_id
         FROM messages
         WHERE id = ?1
         LIMIT 1",
    )
    .bind(&message_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(deleted_metadata.0.is_some());
    assert!(deleted_metadata.1.is_some());
    assert_eq!(deleted_metadata.2, Some("policy violation".to_string()));
    assert!(deleted_metadata.3.is_some());

    let log_res = http_response_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/moderation/log?limit=10&order=desc"),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&log_res), 200);
    let log_json: serde_json::Value = serde_json::from_str(response_body(&log_res)).unwrap();
    let entries = log_json["data"].as_array().unwrap();
    assert!(!entries.is_empty());
    assert_eq!(entries[0]["action_type"], json!("message_delete"));
    assert_eq!(entries[0]["reason"], json!("policy violation"));
    assert_eq!(entries[0]["target_user_id"], json!(target_user_id.as_str()));
}

#[tokio::test]
async fn moderation_reports_create_and_reject_self_and_duplicate_submissions() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "report-owner", [228u8; 32]).await;
    let reporter_token = register_and_authenticate(&addr, "report-member", [229u8; 32]).await;
    let target_token = register_and_authenticate(&addr, "report-target", [230u8; 32]).await;

    let guild_res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &json!({ "name": "Report Guild" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let db_url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&db_url).await.unwrap();
    let guild_id = sqlx::query_scalar::<_, String>("SELECT id FROM guilds WHERE slug = ?1")
        .bind(&guild_slug)
        .fetch_one(&pool)
        .await
        .unwrap();
    let reporter_user_id = user_id_by_username(&pool, "report-member").await;
    let target_user_id = user_id_by_username(&pool, "report-target").await;
    let _owner_user_id = user_id_by_username(&pool, "report-owner").await;
    add_guild_member(&pool, &guild_id, &reporter_user_id).await;
    add_guild_member(&pool, &guild_id, &target_user_id).await;

    let general_channel_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM channels WHERE guild_id = ?1 AND slug = ?2 LIMIT 1",
    )
    .bind(&guild_id)
    .bind("general")
    .fetch_one(&pool)
    .await
    .unwrap();
    for (message_id, author_user_id) in [
        ("report-target-message", target_user_id.as_str()),
        ("report-own-message", reporter_user_id.as_str()),
    ] {
        sqlx::query(
            "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(message_id)
        .bind(&guild_id)
        .bind(&general_channel_id)
        .bind(author_user_id)
        .bind("needs review")
        .bind(0_i64)
        .bind("2026-03-01T00:00:00Z")
        .bind("2026-03-01T00:00:00Z")
        .execute(&pool)
        .await
        .unwrap();
    }

    let message_report_res = http_post_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/reports/messages/{}",
            "report-target-message"
        ),
        &json!({
            "reason": "harmful content",
            "category": "harassment",
        })
        .to_string(),
        &reporter_token,
    )
    .await;
    assert_eq!(response_status(&message_report_res), 201);
    let message_report_json: serde_json::Value =
        serde_json::from_str(response_body(&message_report_res)).unwrap();
    assert_eq!(message_report_json["data"]["target_type"], json!("message"));
    assert_eq!(
        message_report_json["data"]["target_message_id"],
        json!("report-target-message")
    );
    assert_eq!(message_report_json["data"]["status"], json!("pending"));

    let duplicate_message_report = http_post_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/reports/messages/{}",
            "report-target-message"
        ),
        &json!({
            "reason": "second attempt",
        })
        .to_string(),
        &reporter_token,
    )
    .await;
    assert_eq!(response_status(&duplicate_message_report), 409);

    let self_message_report = http_post_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/reports/messages/{}",
            "report-own-message"
        ),
        &json!({
            "reason": "self report",
        })
        .to_string(),
        &reporter_token,
    )
    .await;
    assert_eq!(response_status(&self_message_report), 422);

    let user_report_res = http_post_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/reports/users/{}",
            target_user_id
        ),
        &json!({
            "reason": "impersonation",
            "category": "other",
        })
        .to_string(),
        &reporter_token,
    )
    .await;
    assert_eq!(response_status(&user_report_res), 201);
    let user_report_json: serde_json::Value =
        serde_json::from_str(response_body(&user_report_res)).unwrap();
    assert_eq!(user_report_json["data"]["target_type"], json!("user"));
    assert_eq!(
        user_report_json["data"]["target_user_id"],
        json!(target_user_id.as_str())
    );
    assert_eq!(user_report_json["data"]["status"], json!("pending"));

    let duplicate_user_report = http_post_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/reports/users/{}",
            target_user_id
        ),
        &json!({
            "reason": "duplicate",
        })
        .to_string(),
        &reporter_token,
    )
    .await;
    assert_eq!(response_status(&duplicate_user_report), 409);

    let self_user_report = http_post_with_bearer(
        &addr,
        &format!(
            "/api/v1/guilds/{guild_slug}/moderation/reports/users/{}",
            reporter_user_id
        ),
        &json!({
            "reason": "self user report",
        })
        .to_string(),
        &reporter_token,
    )
    .await;
    assert_eq!(response_status(&self_user_report), 422);

    let stored_count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM reports")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored_count, 2);

    let _ = target_token;
}

#[tokio::test]
async fn moderation_reports_work_for_and_against_guild_owner() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "report-guild-owner", [231u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "report-guild-member", [232u8; 32]).await;
    let outsider_token = register_and_authenticate(&addr, "report-outsider", [233u8; 32]).await;

    let db_url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&db_url).await.unwrap();
    let owner_user_id = user_id_by_username(&pool, "report-guild-owner").await;
    let member_user_id = user_id_by_username(&pool, "report-guild-member").await;
    let outsider_user_id = user_id_by_username(&pool, "report-outsider").await;

    let guild_res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &json!({ "name": "Owner Report Guild" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_id = guild_json["data"]["id"].as_str().unwrap().to_string();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    // Owning some other guild must not count as belonging to this one.
    let other_guild_res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &json!({ "name": "Outsider Guild" }).to_string(),
        &outsider_token,
    )
    .await;
    assert_eq!(response_status(&other_guild_res), 201);

    let invite_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &json!({ "type": "reusable" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&invite_res), 201);
    let invite_json: serde_json::Value = serde_json::from_str(response_body(&invite_res)).unwrap();
    let invite_code = invite_json["data"]["code"].as_str().unwrap().to_string();
    let join_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&join_res), 200);

    let general_channel_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM channels WHERE guild_id = ?1 AND slug = 'general' LIMIT 1",
    )
    .bind(&guild_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    for (message_id, author_user_id) in [
        ("owner-message", &owner_user_id),
        ("member-message", &member_user_id),
    ] {
        sqlx::query(
            "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'needs review', 0, ?5, ?5)",
        )
        .bind(message_id)
        .bind(&guild_id)
        .bind(&general_channel_id)
        .bind(author_user_id)
        .bind("2026-03-01T00:00:00Z")
        .execute(&pool)
        .await
        .unwrap();
    }

    let reports_path = format!("/api/v1/guilds/{guild_slug}/moderation/reports");
    let report_body = json!({ "reason": "needs a look", "category": "other" }).to_string();
    for (case, token, target, expected_status) in [
        (
            "owner reports member",
            &owner_token,
            format!("users/{member_user_id}"),
            201,
        ),
        (
            "owner reports member message",
            &owner_token,
            "messages/member-message".to_string(),
            201,
        ),
        (
            "member reports owner",
            &member_token,
            format!("users/{owner_user_id}"),
            201,
        ),
        (
            "member reports owner message",
            &member_token,
            "messages/owner-message".to_string(),
            201,
        ),
        (
            "outsider reports owner",
            &outsider_token,
            format!("users/{owner_user_id}"),
            403,
        ),
        (
            "outsider reports owner message",
            &outsider_token,
            "messages/owner-message".to_string(),
            403,
        ),
        (
            "owner reports outsider",
            &owner_token,
            format!("users/{outsider_user_id}"),
            422,
        ),
    ] {
        let res = http_post_with_bearer(
            &addr,
            &format!("{reports_path}/{target}"),
            &report_body,
            token,
        )
        .await;
        assert_eq!(response_status(&res), expected_status, "{case}: {res}");
    }

    let queue_res = http_get_with_bearer(&addr, &reports_path, &owner_token).await;
    assert_eq!(response_status(&queue_res), 200);
    let queue_json: serde_json::Value = serde_json::from_str(response_body(&queue_res)).unwrap();
    assert_eq!(queue_json["data"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn websocket_voice_join_rejects_text_channels_and_invalid_payloads() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "voice-invalid-owner", [202u8; 32]).await;
    let guild_body = json!({ "name": "Voice Invalid Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let (mut stream, response) = websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&response), 101);
    let _ = websocket_read_json_with_op(&mut stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
            }
        })
        .to_string(),
    )
    .await;
    let text_channel_error = websocket_read_json_with_op(&mut stream, "error", 1_500)
        .await
        .expect("joining a text channel should fail");
    assert_eq!(text_channel_error["d"]["code"], json!("VALIDATION_ERROR"));

    websocket_send_text_frame(
        &mut stream,
        &json!({
            "op": "c_voice_join",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": 10,
            }
        })
        .to_string(),
    )
    .await;
    let malformed_payload_error = websocket_read_json_with_op(&mut stream, "error", 1_500)
        .await
        .expect("malformed voice payload should fail");
    assert_eq!(
        malformed_payload_error["d"]["code"],
        json!("VALIDATION_ERROR")
    );
    assert_eq!(
        malformed_payload_error["d"]["details"]["reason"],
        json!("invalid_payload_shape")
    );
}

#[tokio::test]
async fn dm_open_requires_shared_guild_membership() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "dm-owner", [141u8; 32]).await;
    let _peer_token = register_and_authenticate(&addr, "dm-peer", [142u8; 32]).await;

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let peer_user_id = user_id_by_username(&pool, "dm-peer").await;

    let open_dm_body = json!({ "user_id": peer_user_id }).to_string();
    let forbidden = http_post_with_bearer(&addr, "/api/v1/dms", &open_dm_body, &owner_token).await;
    assert_eq!(response_status(&forbidden), 403);
    let forbidden_json: serde_json::Value =
        serde_json::from_str(response_body(&forbidden)).unwrap();
    assert_eq!(
        forbidden_json["error"]["message"],
        json!("Direct messages require a shared guild")
    );

    let guild_body = json!({ "name": "DM Shared Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_id = guild_json["data"]["id"].as_str().unwrap().to_string();

    add_guild_member(&pool, &guild_id, &peer_user_id).await;

    let opened = http_post_with_bearer(&addr, "/api/v1/dms", &open_dm_body, &owner_token).await;
    assert_eq!(response_status(&opened), 200);
    let opened_json: serde_json::Value = serde_json::from_str(response_body(&opened)).unwrap();
    assert!(
        opened_json["data"]["dm_slug"]
            .as_str()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false),
        "expected non-empty dm_slug in open DM response"
    );
}

#[tokio::test]
async fn dm_works_between_guild_owner_and_member() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "dm-guild-owner", [143u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "dm-guild-member", [144u8; 32]).await;
    let other_owner_token = register_and_authenticate(&addr, "dm-other-owner", [145u8; 32]).await;

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let owner_user_id = user_id_by_username(&pool, "dm-guild-owner").await;
    let member_user_id = user_id_by_username(&pool, "dm-guild-member").await;

    let guild_body = json!({ "name": "DM Owner Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_slug = guild_json["data"]["slug"].as_str().unwrap().to_string();

    let other_guild_body = json!({ "name": "DM Other Guild" }).to_string();
    let other_guild_res = http_post_with_bearer(
        &addr,
        "/api/v1/guilds",
        &other_guild_body,
        &other_owner_token,
    )
    .await;
    assert_eq!(response_status(&other_guild_res), 201);

    let invite_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/guilds/{guild_slug}/invites"),
        &json!({ "type": "reusable" }).to_string(),
        &owner_token,
    )
    .await;
    assert_eq!(response_status(&invite_res), 201);
    let invite_json: serde_json::Value = serde_json::from_str(response_body(&invite_res)).unwrap();
    let invite_code = invite_json["data"]["code"].as_str().unwrap().to_string();
    let join_res = http_post_with_bearer(
        &addr,
        &format!("/api/v1/invites/{invite_code}/join"),
        "{}",
        &member_token,
    )
    .await;
    assert_eq!(response_status(&join_res), 200);

    let dm_with_owner = json!({ "user_id": owner_user_id }).to_string();
    let dm_with_member = json!({ "user_id": member_user_id }).to_string();

    let opened_by_owner =
        http_post_with_bearer(&addr, "/api/v1/dms", &dm_with_member, &owner_token).await;
    assert_eq!(response_status(&opened_by_owner), 200);
    let opened_by_owner_json: serde_json::Value =
        serde_json::from_str(response_body(&opened_by_owner)).unwrap();
    let dm_slug = opened_by_owner_json["data"]["dm_slug"]
        .as_str()
        .unwrap()
        .to_string();

    let opened_by_member =
        http_post_with_bearer(&addr, "/api/v1/dms", &dm_with_owner, &member_token).await;
    assert_eq!(response_status(&opened_by_member), 200);
    let opened_by_member_json: serde_json::Value =
        serde_json::from_str(response_body(&opened_by_member)).unwrap();
    assert_eq!(
        opened_by_member_json["data"]["dm_slug"],
        json!(dm_slug.as_str())
    );

    for (token, content) in [
        (&owner_token, "hello from the owner"),
        (&member_token, "hello from the member"),
    ] {
        let (mut stream, response) = websocket_connect(&addr, "/ws", Some(token)).await;
        assert_eq!(response_status(&response), 101);
        let _ = websocket_read_json_with_op(&mut stream, "hello", 1_500).await;
        websocket_send_text_frame(
            &mut stream,
            &json!({
                "op": "c_dm_subscribe",
                "d": { "dm_slug": dm_slug.as_str() }
            })
            .to_string(),
        )
        .await;
        websocket_send_text_frame(
            &mut stream,
            &json!({
                "op": "c_dm_message_create",
                "d": { "dm_slug": dm_slug.as_str(), "content": content }
            })
            .to_string(),
        )
        .await;
        let event = websocket_read_json_with_op(&mut stream, "dm_message_create", 1_500)
            .await
            .expect("DM author should receive dm_message_create");
        assert_eq!(event["d"]["content"], json!(content));
    }

    // Owning some other guild does not count as sharing one.
    for body in [&dm_with_owner, &dm_with_member] {
        let forbidden = http_post_with_bearer(&addr, "/api/v1/dms", body, &other_owner_token).await;
        assert_eq!(response_status(&forbidden), 403);
    }
}

#[tokio::test]
async fn dm_history_access_is_limited_to_dm_participants() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "dm-history-owner", [151u8; 32]).await;
    let participant_token =
        register_and_authenticate(&addr, "dm-history-participant", [152u8; 32]).await;
    let outsider_token = register_and_authenticate(&addr, "dm-history-outsider", [153u8; 32]).await;

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let participant_user_id = user_id_by_username(&pool, "dm-history-participant").await;

    let guild_body = json!({ "name": "DM History Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_id = guild_json["data"]["id"].as_str().unwrap().to_string();
    add_guild_member(&pool, &guild_id, &participant_user_id).await;

    let open_dm_body = json!({ "user_id": participant_user_id }).to_string();
    let opened = http_post_with_bearer(&addr, "/api/v1/dms", &open_dm_body, &owner_token).await;
    assert_eq!(response_status(&opened), 200);
    let opened_json: serde_json::Value = serde_json::from_str(response_body(&opened)).unwrap();
    let dm_slug = opened_json["data"]["dm_slug"].as_str().unwrap().to_string();
    let history_path = format!("/api/v1/dms/{dm_slug}/messages");

    let participant_history = http_get_with_bearer(&addr, &history_path, &participant_token).await;
    assert_eq!(response_status(&participant_history), 200);
    let participant_history_json: serde_json::Value =
        serde_json::from_str(response_body(&participant_history)).unwrap();
    assert!(
        participant_history_json["data"].is_array(),
        "participant history response should include data array"
    );

    let outsider_history = http_get_with_bearer(&addr, &history_path, &outsider_token).await;
    assert_eq!(response_status(&outsider_history), 403);
    let outsider_json: serde_json::Value =
        serde_json::from_str(response_body(&outsider_history)).unwrap();
    assert_eq!(
        outsider_json["error"]["message"],
        json!("Only DM participants can access this conversation")
    );
}

#[tokio::test]
async fn dm_message_send_requires_shared_guild_membership() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "dm-send-owner", [156u8; 32]).await;
    let _participant_token =
        register_and_authenticate(&addr, "dm-send-participant", [157u8; 32]).await;

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let participant_user_id = user_id_by_username(&pool, "dm-send-participant").await;

    let guild_body = json!({ "name": "DM Send Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_id = guild_json["data"]["id"].as_str().unwrap().to_string();
    add_guild_member(&pool, &guild_id, &participant_user_id).await;

    let open_dm_body = json!({ "user_id": participant_user_id }).to_string();
    let opened = http_post_with_bearer(&addr, "/api/v1/dms", &open_dm_body, &owner_token).await;
    assert_eq!(response_status(&opened), 200);
    let opened_json: serde_json::Value = serde_json::from_str(response_body(&opened)).unwrap();
    let dm_slug = opened_json["data"]["dm_slug"].as_str().unwrap().to_string();

    sqlx::query("DELETE FROM guild_members WHERE guild_id = ?1 AND user_id = ?2")
        .bind(&guild_id)
        .bind(&participant_user_id)
        .execute(&pool)
        .await
        .unwrap();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_dm_message_create",
            "d": {
                "dm_slug": dm_slug.as_str(),
                "content": "still there?"
            }
        })
        .to_string(),
    )
    .await;

    let error_event = websocket_read_json_with_op(&mut owner_stream, "error", 1_500)
        .await
        .expect("message send should fail without shared guild");
    assert_eq!(error_event["d"]["code"], json!("FORBIDDEN"));
    assert_eq!(
        error_event["d"]["message"],
        json!("Direct messages require a shared guild")
    );
}

#[tokio::test]
async fn websocket_dm_message_fanout_targets_dm_participants_only() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "dm-ws-owner", [161u8; 32]).await;
    let participant_token =
        register_and_authenticate(&addr, "dm-ws-participant", [162u8; 32]).await;
    let outsider_token = register_and_authenticate(&addr, "dm-ws-outsider", [163u8; 32]).await;

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let participant_user_id = user_id_by_username(&pool, "dm-ws-participant").await;

    let guild_body = json!({ "name": "DM WS Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_id = guild_json["data"]["id"].as_str().unwrap().to_string();
    add_guild_member(&pool, &guild_id, &participant_user_id).await;

    let open_dm_body = json!({ "user_id": participant_user_id }).to_string();
    let opened = http_post_with_bearer(&addr, "/api/v1/dms", &open_dm_body, &owner_token).await;
    assert_eq!(response_status(&opened), 200);
    let opened_json: serde_json::Value = serde_json::from_str(response_body(&opened)).unwrap();
    let dm_slug = opened_json["data"]["dm_slug"].as_str().unwrap().to_string();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    let (mut participant_stream, participant_response) =
        websocket_connect(&addr, "/ws", Some(&participant_token)).await;
    let (mut outsider_stream, outsider_response) =
        websocket_connect(&addr, "/ws", Some(&outsider_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    assert_eq!(response_status(&participant_response), 101);
    assert_eq!(response_status(&outsider_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut participant_stream, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut outsider_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_dm_subscribe",
            "d": { "dm_slug": dm_slug.as_str() }
        })
        .to_string(),
    )
    .await;
    websocket_send_text_frame(
        &mut participant_stream,
        &json!({
            "op": "c_dm_subscribe",
            "d": { "dm_slug": dm_slug.as_str() }
        })
        .to_string(),
    )
    .await;
    websocket_send_text_frame(
        &mut outsider_stream,
        &json!({
            "op": "c_dm_subscribe",
            "d": { "dm_slug": dm_slug.as_str() }
        })
        .to_string(),
    )
    .await;

    let outsider_error = websocket_read_json_with_op(&mut outsider_stream, "error", 1_500)
        .await
        .expect("outsider DM subscribe should return error");
    assert_eq!(outsider_error["d"]["code"], json!("FORBIDDEN"));

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_dm_message_create",
            "d": {
                "dm_slug": dm_slug.as_str(),
                "content": "hello <b>dm</b>",
                "client_nonce": "dm-nonce-1"
            }
        })
        .to_string(),
    )
    .await;

    let owner_event = websocket_read_json_with_op(&mut owner_stream, "dm_message_create", 1_500)
        .await
        .expect("DM owner should receive dm_message_create");
    let participant_event =
        websocket_read_json_with_op(&mut participant_stream, "dm_message_create", 1_500)
            .await
            .expect("DM participant should receive dm_message_create");
    let outsider_event =
        websocket_read_json_with_op(&mut outsider_stream, "dm_message_create", 700).await;

    assert_eq!(owner_event["d"]["dm_slug"], json!(dm_slug.as_str()));
    assert_eq!(owner_event["d"]["content"], json!("hello <b>dm</b>"));
    assert_eq!(participant_event["d"]["id"], owner_event["d"]["id"]);
    assert!(
        outsider_event.is_none(),
        "non-participant unexpectedly received dm_message_create"
    );
}

#[tokio::test]
async fn websocket_dm_activity_is_emitted_for_non_author_participants() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "dm-activity-owner", [171u8; 32]).await;
    let participant_token =
        register_and_authenticate(&addr, "dm-activity-participant", [172u8; 32]).await;

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let owner_user_id = user_id_by_username(&pool, "dm-activity-owner").await;
    let participant_user_id = user_id_by_username(&pool, "dm-activity-participant").await;

    let guild_body = json!({ "name": "DM Activity Guild" }).to_string();
    let guild_res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&guild_res), 201);
    let guild_json: serde_json::Value = serde_json::from_str(response_body(&guild_res)).unwrap();
    let guild_id = guild_json["data"]["id"].as_str().unwrap().to_string();
    add_guild_member(&pool, &guild_id, &participant_user_id).await;

    let open_dm_body = json!({ "user_id": participant_user_id }).to_string();
    let opened = http_post_with_bearer(&addr, "/api/v1/dms", &open_dm_body, &owner_token).await;
    assert_eq!(response_status(&opened), 200);
    let opened_json: serde_json::Value = serde_json::from_str(response_body(&opened)).unwrap();
    let dm_slug = opened_json["data"]["dm_slug"].as_str().unwrap().to_string();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    let (mut participant_stream, participant_response) =
        websocket_connect(&addr, "/ws", Some(&participant_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    assert_eq!(response_status(&participant_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut participant_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_dm_message_create",
            "d": {
                "dm_slug": dm_slug.as_str(),
                "content": "ping unread"
            }
        })
        .to_string(),
    )
    .await;

    let activity_event = websocket_read_json_with_op(&mut participant_stream, "dm_activity", 1_500)
        .await
        .expect("participant should receive dm_activity event");
    assert_eq!(activity_event["d"]["dm_slug"], json!(dm_slug.as_str()));
    assert_eq!(
        activity_event["d"]["actor_user_id"],
        json!(owner_user_id.as_str())
    );

    let owner_activity = websocket_read_json_with_op(&mut owner_stream, "dm_activity", 700).await;
    assert!(
        owner_activity.is_none(),
        "author unexpectedly received dm_activity event"
    );
}

#[tokio::test]
async fn websocket_channel_fanout_is_targeted_and_rate_limited() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;
    let token_a = register_and_authenticate(&addr, "ws-target-a", [66u8; 32]).await;
    let token_b = register_and_authenticate(&addr, "ws-target-b", [67u8; 32]).await;

    let (mut stream_a, response_a) = websocket_connect(&addr, "/ws", Some(&token_a)).await;
    let (mut stream_b, response_b) = websocket_connect(&addr, "/ws", Some(&token_b)).await;
    assert_eq!(response_status(&response_a), 101);
    assert_eq!(response_status(&response_b), 101);

    let _ = websocket_read_json_with_op(&mut stream_a, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut stream_b, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut stream_a,
        r#"{"op":"c_subscribe","d":{"guild_slug":"lobby","channel_slug":"general"}}"#,
    )
    .await;
    websocket_send_text_frame(
        &mut stream_b,
        r#"{"op":"c_subscribe","d":{"guild_slug":"lobby","channel_slug":"random"}}"#,
    )
    .await;
    let _ = websocket_read_json_with_op(&mut stream_a, "channel_update", 1_500).await;
    let _ = websocket_read_json_with_op(&mut stream_b, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut stream_a,
        r#"{"op":"c_typing_start","d":{"guild_slug":"lobby","channel_slug":"general"}}"#,
    )
    .await;

    let typing_event = websocket_read_json_with_op(&mut stream_a, "typing_start", 1_500)
        .await
        .expect("subscribed client should receive typing_start");
    assert_eq!(typing_event["d"]["guild_slug"], json!("lobby"));
    assert_eq!(typing_event["d"]["channel_slug"], json!("general"));

    let other_channel_event = websocket_read_json_with_op(&mut stream_b, "typing_start", 500).await;
    assert!(
        other_channel_event.is_none(),
        "non-subscribed connection unexpectedly received typing_start event"
    );

    for _ in 0..40 {
        websocket_send_text_frame(
            &mut stream_a,
            r#"{"op":"c_typing_start","d":{"guild_slug":"lobby","channel_slug":"general"}}"#,
        )
        .await;
    }

    let rate_limit_event = websocket_read_json_with_op(&mut stream_a, "error", 2_000)
        .await
        .expect("expected websocket rate-limit error");
    assert_eq!(rate_limit_event["d"]["code"], json!("RATE_LIMITED"));
    assert_eq!(
        rate_limit_event["d"]["details"]["op"],
        json!("c_typing_start")
    );
}

#[tokio::test]
async fn websocket_message_create_persists_then_broadcasts_to_subscribed_peers() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "ws-msg-owner", [101u8; 32]).await;
    let peer_token = register_and_authenticate(&addr, "ws-msg-peer", [102u8; 32]).await;

    let guild_body = json!({ "name": "Message Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild["data"]["id"].as_str().unwrap().to_string();

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let owner_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("ws-msg-owner")
        .fetch_one(&pool)
        .await
        .unwrap();
    let peer_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("ws-msg-peer")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
         VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&peer_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    let (mut peer_stream, peer_response) = websocket_connect(&addr, "/ws", Some(&peer_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    assert_eq!(response_status(&peer_response), 101);

    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut peer_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    websocket_send_text_frame(
        &mut peer_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "channel_update", 1_500).await;
    let _ = websocket_read_json_with_op(&mut peer_stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_create",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "content": "Hello <b>team</b>",
                "client_nonce": "nonce-1"
            }
        })
        .to_string(),
    )
    .await;

    let owner_event = websocket_read_json_with_op(&mut owner_stream, "message_create", 1_500)
        .await
        .expect("owner should receive message_create");
    let peer_event = websocket_read_json_with_op(&mut peer_stream, "message_create", 1_500)
        .await
        .expect("peer should receive message_create");

    assert_eq!(owner_event["d"]["guild_slug"], json!(guild_slug.as_str()));
    assert_eq!(owner_event["d"]["channel_slug"], json!("general"));
    assert_eq!(owner_event["d"]["author_user_id"], json!(owner_id.as_str()));
    assert_eq!(owner_event["d"]["content"], json!("Hello <b>team</b>"));
    assert_eq!(owner_event["d"]["client_nonce"], json!("nonce-1"));
    let owner_embeds = owner_event["d"]["embeds"]
        .as_array()
        .expect("expected embeds array");
    assert!(owner_embeds.is_empty());
    assert_eq!(peer_event["d"]["id"], owner_event["d"]["id"]);
    assert_eq!(peer_event["d"]["content"], json!("Hello <b>team</b>"));

    let message_id = owner_event["d"]["id"].as_str().unwrap().to_string();
    let channel_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM channels WHERE guild_id = ?1 AND slug = ?2",
    )
    .bind(&guild_id)
    .bind("general")
    .fetch_one(&pool)
    .await
    .unwrap();

    let persisted_count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM messages
         WHERE id = ?1
           AND guild_id = ?2
           AND channel_id = ?3
           AND author_user_id = ?4
           AND content = ?5",
    )
    .bind(&message_id)
    .bind(&guild_id)
    .bind(&channel_id)
    .bind(&owner_id)
    .bind("Hello <b>team</b>")
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(persisted_count, 1);
}

#[tokio::test]
async fn websocket_channel_activity_fanout_respects_channel_visibility() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "ws-activity-owner", [113u8; 32]).await;
    let peer_token = register_and_authenticate(&addr, "ws-activity-peer", [114u8; 32]).await;

    let guild_body = json!({ "name": "Activity Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild["data"]["id"].as_str().unwrap().to_string();
    let channels_path = format!("/api/v1/guilds/{guild_slug}/channels");
    let random_body = json!({ "name": "random", "channel_type": "text" }).to_string();
    let res = http_post_with_bearer(&addr, &channels_path, &random_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let peer_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("ws-activity-peer")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
         VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&peer_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();
    let default_role_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM roles WHERE guild_id = ?1 AND is_default = 1 LIMIT 1",
    )
    .bind(&guild_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let general_channel_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM channels WHERE guild_id = ?1 AND slug = ?2",
    )
    .bind(&guild_id)
    .bind("general")
    .fetch_one(&pool)
    .await
    .unwrap();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    let (mut peer_stream, peer_response) = websocket_connect(&addr, "/ws", Some(&peer_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    assert_eq!(response_status(&peer_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut peer_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    websocket_send_text_frame(
        &mut peer_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "random"
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "channel_update", 1_500).await;
    let _ = websocket_read_json_with_op(&mut peer_stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_create",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "content": "visible activity"
            }
        })
        .to_string(),
    )
    .await;

    let _ = websocket_read_json_with_op(&mut owner_stream, "message_create", 1_500).await;
    let activity_event = websocket_read_json_with_op(&mut peer_stream, "channel_activity", 1_500)
        .await
        .expect("peer should receive channel activity for visible channels");
    assert_eq!(
        activity_event["d"]["guild_slug"],
        json!(guild_slug.as_str())
    );
    assert_eq!(activity_event["d"]["channel_slug"], json!("general"));

    sqlx::query(
        "INSERT INTO channel_permission_overrides (channel_id, role_id, allow_bitflag, deny_bitflag)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(&general_channel_id)
    .bind(&default_role_id)
    .bind(0_i64)
    .bind(4096_i64)
    .execute(&pool)
    .await
    .unwrap();

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_create",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "content": "hidden activity"
            }
        })
        .to_string(),
    )
    .await;

    let _ = websocket_read_json_with_op(&mut owner_stream, "message_create", 1_500).await;
    let hidden_activity =
        websocket_read_json_with_op(&mut peer_stream, "channel_activity", 700).await;
    assert!(
        hidden_activity.is_none(),
        "channel_activity leaked to a member without VIEW_CHANNEL permission"
    );
}

#[tokio::test]
async fn websocket_message_create_rejects_forbidden_and_invalid_payloads() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    write_server_config(&dir.join("config.toml"), "127.0.0.1", port, None);
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "ws-msg-owner-2", [111u8; 32]).await;
    let outsider_token = register_and_authenticate(&addr, "ws-msg-outsider", [112u8; 32]).await;

    let guild_body = json!({ "name": "Forbidden Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();

    let (mut outsider_stream, outsider_response) =
        websocket_connect(&addr, "/ws", Some(&outsider_token)).await;
    assert_eq!(response_status(&outsider_response), 101);
    let _ = websocket_read_json_with_op(&mut outsider_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut outsider_stream,
        &json!({
            "op": "c_message_create",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "content": "hi from outsider"
            }
        })
        .to_string(),
    )
    .await;
    let outsider_error = websocket_read_json_with_op(&mut outsider_stream, "error", 1_500)
        .await
        .expect("outsider should receive forbidden error");
    assert_eq!(outsider_error["d"]["code"], json!("FORBIDDEN"));

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_create",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "content": "   "
            }
        })
        .to_string(),
    )
    .await;
    let empty_content_error = websocket_read_json_with_op(&mut owner_stream, "error", 1_500)
        .await
        .expect("empty message should return validation error");
    assert_eq!(empty_content_error["d"]["code"], json!("VALIDATION_ERROR"));

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_create",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "content": 123
            }
        })
        .to_string(),
    )
    .await;
    let invalid_payload_error = websocket_read_json_with_op(&mut owner_stream, "error", 1_500)
        .await
        .expect("invalid payload shape should return validation error");
    assert_eq!(
        invalid_payload_error["d"]["code"],
        json!("VALIDATION_ERROR")
    );
    assert_eq!(
        invalid_payload_error["d"]["details"]["reason"],
        json!("invalid_payload_shape")
    );
}

#[tokio::test]
async fn websocket_message_update_and_delete_broadcast_to_subscribed_peers() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "ws-msg-owner-3", [131u8; 32]).await;
    let peer_token = register_and_authenticate(&addr, "ws-msg-peer-3", [132u8; 32]).await;

    let guild_body = json!({ "name": "Message Update Guild" }).to_string();
    let res = http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&res), 201);
    let guild: serde_json::Value = serde_json::from_str(response_body(&res)).unwrap();
    let guild_slug = guild["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild["data"]["id"].as_str().unwrap().to_string();

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let peer_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("ws-msg-peer-3")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
         VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&peer_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    let (mut peer_stream, peer_response) = websocket_connect(&addr, "/ws", Some(&peer_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    assert_eq!(response_status(&peer_response), 101);

    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut peer_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    websocket_send_text_frame(
        &mut peer_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "channel_update", 1_500).await;
    let _ = websocket_read_json_with_op(&mut peer_stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_create",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "content": "Initial message"
            }
        })
        .to_string(),
    )
    .await;
    let owner_create = websocket_read_json_with_op(&mut owner_stream, "message_create", 1_500)
        .await
        .expect("owner should receive message_create");
    let peer_create = websocket_read_json_with_op(&mut peer_stream, "message_create", 1_500)
        .await
        .expect("peer should receive message_create");
    assert_eq!(peer_create["d"]["id"], owner_create["d"]["id"]);

    let message_id = owner_create["d"]["id"].as_str().unwrap().to_string();
    let created_at = owner_create["d"]["created_at"]
        .as_str()
        .unwrap()
        .to_string();

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_update",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "message_id": message_id.as_str(),
                "content": "Edited <script>alert(1)</script>"
            }
        })
        .to_string(),
    )
    .await;

    let owner_update = websocket_read_json_with_op(&mut owner_stream, "message_update", 1_500)
        .await
        .expect("owner should receive message_update");
    let peer_update = websocket_read_json_with_op(&mut peer_stream, "message_update", 1_500)
        .await
        .expect("peer should receive message_update");

    assert_eq!(owner_update["d"]["id"], json!(message_id.as_str()));
    assert_eq!(peer_update["d"]["id"], json!(message_id.as_str()));
    assert_eq!(
        owner_update["d"]["content"],
        json!("Edited <script>alert(1)</script>")
    );
    assert_eq!(
        peer_update["d"]["content"],
        json!("Edited <script>alert(1)</script>")
    );
    assert_eq!(owner_update["d"]["created_at"], json!(created_at.as_str()));
    assert_ne!(
        owner_update["d"]["updated_at"],
        owner_update["d"]["created_at"]
    );

    let persisted = sqlx::query_as::<_, (String, String, String)>(
        "SELECT content, created_at, updated_at
         FROM messages
         WHERE id = ?1
         LIMIT 1",
    )
    .bind(&message_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(persisted.0, "Edited <script>alert(1)</script>");
    assert_eq!(persisted.1, created_at);
    assert_ne!(persisted.1, persisted.2);

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_delete",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "message_id": message_id.as_str()
            }
        })
        .to_string(),
    )
    .await;

    let owner_delete = websocket_read_json_with_op(&mut owner_stream, "message_delete", 1_500)
        .await
        .expect("owner should receive message_delete");
    let peer_delete = websocket_read_json_with_op(&mut peer_stream, "message_delete", 1_500)
        .await
        .expect("peer should receive message_delete");
    assert_eq!(owner_delete["d"]["id"], json!(message_id.as_str()));
    assert_eq!(peer_delete["d"]["id"], json!(message_id.as_str()));

    let deleted_count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM messages WHERE id = ?1")
        .bind(&message_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(deleted_count, 0);
}

#[tokio::test]
async fn websocket_message_update_delete_reject_non_owner_and_invalid_payloads() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "ws-msg-owner-4", [141u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "ws-msg-member-4", [142u8; 32]).await;

    let guild_body = json!({ "name": "Message Update Forbidden Guild" }).to_string();
    let create_res =
        http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&create_res), 201);
    let guild_payload: serde_json::Value =
        serde_json::from_str(response_body(&create_res)).unwrap();
    let guild_slug = guild_payload["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild_payload["data"]["id"].as_str().unwrap().to_string();

    let db_url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&db_url).await.unwrap();
    let member_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("ws-msg-member-4")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
         VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&member_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    let (mut member_stream, member_response) =
        websocket_connect(&addr, "/ws", Some(&member_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    assert_eq!(response_status(&member_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut member_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    websocket_send_text_frame(
        &mut member_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "channel_update", 1_500).await;
    let _ = websocket_read_json_with_op(&mut member_stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_create",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "content": "Owned message"
            }
        })
        .to_string(),
    )
    .await;
    let owner_create = websocket_read_json_with_op(&mut owner_stream, "message_create", 1_500)
        .await
        .expect("owner should receive message_create");
    let _ = websocket_read_json_with_op(&mut member_stream, "message_create", 1_500).await;
    let message_id = owner_create["d"]["id"].as_str().unwrap().to_string();

    websocket_send_text_frame(
        &mut member_stream,
        &json!({
            "op": "c_message_update",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "message_id": message_id.as_str(),
                "content": "hijack"
            }
        })
        .to_string(),
    )
    .await;
    let member_update_error = websocket_read_json_with_op(&mut member_stream, "error", 1_500)
        .await
        .expect("member update should be forbidden");
    assert_eq!(member_update_error["d"]["code"], json!("FORBIDDEN"));

    websocket_send_text_frame(
        &mut member_stream,
        &json!({
            "op": "c_message_delete",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "message_id": message_id.as_str()
            }
        })
        .to_string(),
    )
    .await;
    let member_delete_error = websocket_read_json_with_op(&mut member_stream, "error", 1_500)
        .await
        .expect("member delete should be forbidden");
    assert_eq!(member_delete_error["d"]["code"], json!("FORBIDDEN"));

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_update",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "message_id": message_id.as_str(),
                "content": "   "
            }
        })
        .to_string(),
    )
    .await;
    let invalid_edit_error = websocket_read_json_with_op(&mut owner_stream, "error", 1_500)
        .await
        .expect("blank edit content should return validation error");
    assert_eq!(invalid_edit_error["d"]["code"], json!("VALIDATION_ERROR"));

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_delete",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    let invalid_delete_error = websocket_read_json_with_op(&mut owner_stream, "error", 1_500)
        .await
        .expect("missing message_id should return validation error");
    assert_eq!(invalid_delete_error["d"]["code"], json!("VALIDATION_ERROR"));
}

#[tokio::test]
async fn websocket_message_reaction_toggle_broadcasts_and_enforces_permissions() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "ws-react-owner", [151u8; 32]).await;
    let peer_token = register_and_authenticate(&addr, "ws-react-peer", [152u8; 32]).await;

    let guild_body = json!({ "name": "Reaction Guild" }).to_string();
    let create_res =
        http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&create_res), 201);
    let guild_payload: serde_json::Value =
        serde_json::from_str(response_body(&create_res)).unwrap();
    let guild_slug = guild_payload["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild_payload["data"]["id"].as_str().unwrap().to_string();

    let db_url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&db_url).await.unwrap();
    let peer_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("ws-react-peer")
        .fetch_one(&pool)
        .await
        .unwrap();
    let default_role_id = sqlx::query_scalar::<_, String>(
        "SELECT id
         FROM roles
         WHERE guild_id = ?1
           AND is_default = 1
         LIMIT 1",
    )
    .bind(&guild_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let channel_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM channels WHERE guild_id = ?1 AND slug = ?2",
    )
    .bind(&guild_id)
    .bind("general")
    .fetch_one(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
         VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&peer_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();

    let (mut owner_stream, owner_response) =
        websocket_connect(&addr, "/ws", Some(&owner_token)).await;
    let (mut peer_stream, peer_response) = websocket_connect(&addr, "/ws", Some(&peer_token)).await;
    assert_eq!(response_status(&owner_response), 101);
    assert_eq!(response_status(&peer_response), 101);
    let _ = websocket_read_json_with_op(&mut owner_stream, "hello", 1_500).await;
    let _ = websocket_read_json_with_op(&mut peer_stream, "hello", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    websocket_send_text_frame(
        &mut peer_stream,
        &json!({
            "op": "c_subscribe",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general"
            }
        })
        .to_string(),
    )
    .await;
    let _ = websocket_read_json_with_op(&mut owner_stream, "channel_update", 1_500).await;
    let _ = websocket_read_json_with_op(&mut peer_stream, "channel_update", 1_500).await;

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_create",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "content": "Reaction target"
            }
        })
        .to_string(),
    )
    .await;
    let owner_create = websocket_read_json_with_op(&mut owner_stream, "message_create", 1_500)
        .await
        .expect("owner should receive message_create");
    let _ = websocket_read_json_with_op(&mut peer_stream, "message_create", 1_500).await;
    let message_id = owner_create["d"]["id"].as_str().unwrap().to_string();

    websocket_send_text_frame(
        &mut peer_stream,
        &json!({
            "op": "c_message_reaction_toggle",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "message_id": message_id.as_str(),
                "emoji": "👍"
            }
        })
        .to_string(),
    )
    .await;
    let owner_reaction =
        websocket_read_json_with_op(&mut owner_stream, "message_reaction_update", 1_500)
            .await
            .expect("owner should receive reaction update");
    let peer_reaction =
        websocket_read_json_with_op(&mut peer_stream, "message_reaction_update", 1_500)
            .await
            .expect("peer should receive reaction update");
    assert_eq!(
        owner_reaction["d"]["message_id"],
        json!(message_id.as_str())
    );
    assert_eq!(owner_reaction["d"]["reactions"][0]["emoji"], json!("👍"));
    assert_eq!(owner_reaction["d"]["reactions"][0]["count"], json!(1));
    assert_eq!(owner_reaction["d"]["reactions"][0]["reacted"], json!(false));
    assert_eq!(
        owner_reaction["d"]["reactions"][0]["actors"][0]["user_id"],
        json!(peer_id.as_str())
    );
    assert_eq!(peer_reaction["d"]["reactions"][0]["reacted"], json!(true));
    assert_eq!(
        peer_reaction["d"]["reactions"][0]["actors"][0]["user_id"],
        json!(peer_id.as_str())
    );

    websocket_send_text_frame(
        &mut owner_stream,
        &json!({
            "op": "c_message_reaction_toggle",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "message_id": message_id.as_str(),
                "emoji": "👍"
            }
        })
        .to_string(),
    )
    .await;
    let owner_multi =
        websocket_read_json_with_op(&mut owner_stream, "message_reaction_update", 1_500)
            .await
            .expect("owner should receive second reaction update");
    let _ = websocket_read_json_with_op(&mut peer_stream, "message_reaction_update", 1_500).await;
    assert_eq!(owner_multi["d"]["reactions"][0]["count"], json!(2));

    sqlx::query(
        "INSERT INTO channel_permission_overrides (channel_id, role_id, allow_bitflag, deny_bitflag)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO NOTHING",
    )
    .bind(&channel_id)
    .bind(&default_role_id)
    .bind(0_i64)
    .bind(1024_i64)
    .execute(&pool)
    .await
    .unwrap();

    websocket_send_text_frame(
        &mut peer_stream,
        &json!({
            "op": "c_message_reaction_toggle",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "message_id": message_id.as_str(),
                "emoji": "🎉"
            }
        })
        .to_string(),
    )
    .await;
    let forbidden_add = websocket_read_json_with_op(&mut peer_stream, "error", 1_500)
        .await
        .expect("peer add should be forbidden when ADD_REACTIONS is denied");
    assert_eq!(forbidden_add["d"]["code"], json!("FORBIDDEN"));

    websocket_send_text_frame(
        &mut peer_stream,
        &json!({
            "op": "c_message_reaction_toggle",
            "d": {
                "guild_slug": guild_slug.as_str(),
                "channel_slug": "general",
                "message_id": message_id.as_str(),
                "emoji": "👍"
            }
        })
        .to_string(),
    )
    .await;
    let peer_remove =
        websocket_read_json_with_op(&mut peer_stream, "message_reaction_update", 1_500)
            .await
            .expect("peer should still be able to remove existing reaction");
    let _ = websocket_read_json_with_op(&mut owner_stream, "message_reaction_update", 1_500).await;
    assert_eq!(peer_remove["d"]["reactions"][0]["count"], json!(1));
    assert_eq!(peer_remove["d"]["reactions"][0]["reacted"], json!(false));

    let persisted_count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*)
         FROM message_reactions
         WHERE message_id = ?1
           AND emoji = ?2",
    )
    .bind(&message_id)
    .bind("👍")
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(persisted_count, 1);
}

#[tokio::test]
async fn rest_message_history_supports_cursor_pagination_and_permissions() {
    use serde_json::json;

    let port = pick_free_port();
    let dir = new_temp_dir();
    let db_path = dir.join("discool.db");
    fs::write(&db_path, "").unwrap();
    write_server_config_with_db_url(
        &dir.join("config.toml"),
        "127.0.0.1",
        port,
        None,
        "sqlite://./discool.db",
    );
    let mut server = spawn_server(&dir, |_| {});

    let addr = format!("127.0.0.1:{port}");
    wait_for_http_status(&mut server.child, &addr, "/readyz", 200).await;

    let owner_token = register_and_authenticate(&addr, "rest-msg-owner", [121u8; 32]).await;
    let member_token = register_and_authenticate(&addr, "rest-msg-member", [122u8; 32]).await;
    let outsider_token = register_and_authenticate(&addr, "rest-msg-outsider", [123u8; 32]).await;

    let guild_body = json!({ "name": "History Guild" }).to_string();
    let create_guild_res =
        http_post_with_bearer(&addr, "/api/v1/guilds", &guild_body, &owner_token).await;
    assert_eq!(response_status(&create_guild_res), 201);
    let guild_payload: serde_json::Value =
        serde_json::from_str(response_body(&create_guild_res)).unwrap();
    let guild_slug = guild_payload["data"]["slug"].as_str().unwrap().to_string();
    let guild_id = guild_payload["data"]["id"].as_str().unwrap().to_string();

    let url = format!("sqlite:{}", db_path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    let owner_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("rest-msg-owner")
        .fetch_one(&pool)
        .await
        .unwrap();
    let member_id = sqlx::query_scalar::<_, String>("SELECT id FROM users WHERE username = ?1")
        .bind("rest-msg-member")
        .fetch_one(&pool)
        .await
        .unwrap();
    let channel_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM channels WHERE guild_id = ?1 AND slug = ?2",
    )
    .bind(&guild_id)
    .bind("general")
    .fetch_one(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO guild_members (guild_id, user_id, joined_at, joined_via_invite_code)
         VALUES (?1, ?2, ?3, NULL)",
    )
    .bind(&guild_id)
    .bind(&member_id)
    .bind("2026-02-28T00:00:00Z")
    .execute(&pool)
    .await
    .unwrap();

    let seed_messages = [
        ("msg-001", "Older A", "2026-02-28T00:00:01Z"),
        ("msg-002", "Older B", "2026-02-28T00:00:01Z"),
        ("msg-003", "Recent A", "2026-02-28T00:00:02Z"),
        ("msg-004", "Recent B", "2026-02-28T00:00:03Z"),
    ];
    for (message_id, content, created_at) in seed_messages {
        sqlx::query(
            "INSERT INTO messages (id, guild_id, channel_id, author_user_id, content, is_system, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?6)",
        )
        .bind(message_id)
        .bind(&guild_id)
        .bind(&channel_id)
        .bind(&owner_id)
        .bind(content)
        .bind(created_at)
        .execute(&pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO message_reactions (message_id, user_id, emoji, created_at)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind("msg-003")
    .bind(&owner_id)
    .bind("😀")
    .bind("2026-02-28T00:00:04Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO message_reactions (message_id, user_id, emoji, created_at)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind("msg-003")
    .bind(&member_id)
    .bind("😀")
    .bind("2026-02-28T00:00:05Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO message_reactions (message_id, user_id, emoji, created_at)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind("msg-004")
    .bind(&owner_id)
    .bind("🎉")
    .bind("2026-02-28T00:00:06Z")
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO message_embeds (id, message_id, url, normalized_url, title, description, thumbnail_url, domain, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind("embed-1")
    .bind("msg-003")
    .bind("https://example.com/article")
    .bind("https://example.com/article")
    .bind("Example article")
    .bind("Example description")
    .bind("https://example.com/thumb.png")
    .bind("example.com")
    .bind("2026-02-28T00:00:07Z")
    .execute(&pool)
    .await
    .unwrap();

    let first_path = format!("/api/v1/guilds/{guild_slug}/channels/general/messages?limit=2");
    let first_res = http_get_with_bearer(&addr, &first_path, &member_token).await;
    assert_eq!(response_status(&first_res), 200);
    let first_payload: serde_json::Value = serde_json::from_str(response_body(&first_res)).unwrap();
    let first_data = first_payload["data"].as_array().unwrap();
    assert_eq!(first_data.len(), 2);
    assert_eq!(first_data[0]["id"], json!("msg-003"));
    assert_eq!(first_data[1]["id"], json!("msg-004"));
    assert_eq!(first_data[0]["reactions"][0]["emoji"], json!("😀"));
    assert_eq!(first_data[0]["reactions"][0]["count"], json!(2));
    assert_eq!(first_data[0]["reactions"][0]["reacted"], json!(true));
    assert_eq!(
        first_data[0]["reactions"][0]["actors"][0]["user_id"],
        json!(owner_id.as_str())
    );
    assert_eq!(
        first_data[0]["embeds"][0]["url"],
        json!("https://example.com/article")
    );
    assert_eq!(first_data[0]["embeds"][0]["domain"], json!("example.com"));
    let thumbnail_path =
        format!("/api/v1/guilds/{guild_slug}/channels/general/embed-thumbnails/embed-1");
    assert_eq!(
        first_data[0]["embeds"][0]["thumbnail_url"],
        json!(thumbnail_path)
    );
    let png = b"\x89PNG\r\n\x1a\npreview";
    sqlx::query(
        "INSERT INTO embed_thumbnail_cache (source_url, mime_type, image_bytes, retry_after)
         VALUES (?1, 'image/png', ?2, 0)",
    )
    .bind("https://example.com/thumb.png")
    .bind(png.as_slice())
    .execute(&pool)
    .await
    .unwrap();

    let thumbnail_res = http_get_bytes_with_bearer(&addr, &thumbnail_path, &member_token).await;
    let (headers, body) = response_header_and_body_bytes(&thumbnail_res);
    assert_eq!(response_status(&headers), 200);
    assert_eq!(
        response_header(&headers, "content-type").as_deref(),
        Some("image/png")
    );
    assert_eq!(
        response_header(&headers, "x-content-type-options").as_deref(),
        Some("nosniff")
    );
    assert_eq!(
        response_header(&headers, "vary").as_deref(),
        Some("Authorization")
    );
    assert!(
        response_header(&headers, "content-security-policy")
            .unwrap()
            .contains("img-src 'self' data: blob:;")
    );
    assert_eq!(body, png);
    assert_eq!(try_http_status(&addr, &thumbnail_path).await.unwrap(), 401);
    let outsider_thumbnail = http_get_with_bearer(&addr, &thumbnail_path, &outsider_token).await;
    assert_eq!(response_status(&outsider_thumbnail), 403);
    assert_eq!(first_data[1]["reactions"][0]["emoji"], json!("🎉"));
    assert_eq!(first_data[1]["reactions"][0]["count"], json!(1));
    assert_eq!(first_data[1]["reactions"][0]["reacted"], json!(false));
    assert_eq!(
        first_data[1]["reactions"][0]["actors"][0]["user_id"],
        json!(owner_id.as_str())
    );
    let second_message_embeds = first_data[1]["embeds"]
        .as_array()
        .expect("expected embeds array for second message");
    assert!(second_message_embeds.is_empty());
    let cursor = first_payload["cursor"]
        .as_str()
        .expect("expected history cursor on first page")
        .to_string();

    let second_path =
        format!("/api/v1/guilds/{guild_slug}/channels/general/messages?limit=2&before={cursor}");
    let second_res = http_get_with_bearer(&addr, &second_path, &member_token).await;
    assert_eq!(response_status(&second_res), 200);
    let second_payload: serde_json::Value =
        serde_json::from_str(response_body(&second_res)).unwrap();
    let second_data = second_payload["data"].as_array().unwrap();
    assert_eq!(second_data.len(), 2);
    assert_eq!(second_data[0]["id"], json!("msg-001"));
    assert_eq!(second_data[1]["id"], json!("msg-002"));
    assert!(second_payload["cursor"].is_null());

    let forbidden_res = http_get_with_bearer(&addr, &first_path, &outsider_token).await;
    assert_eq!(response_status(&forbidden_res), 403);
    let forbidden_payload: serde_json::Value =
        serde_json::from_str(response_body(&forbidden_res)).unwrap();
    assert_eq!(forbidden_payload["error"]["code"], json!("FORBIDDEN"));

    sqlx::query("UPDATE messages SET deleted_at = '2026-02-28T00:00:08Z' WHERE id = 'msg-003'")
        .execute(&pool)
        .await
        .unwrap();
    let deleted_thumbnail = http_get_with_bearer(&addr, &thumbnail_path, &member_token).await;
    assert_eq!(response_status(&deleted_thumbnail), 404);

    let invalid_cursor_path =
        format!("/api/v1/guilds/{guild_slug}/channels/general/messages?before=bad-cursor");
    let invalid_cursor_res = http_get_with_bearer(&addr, &invalid_cursor_path, &member_token).await;
    assert_eq!(response_status(&invalid_cursor_res), 422);
    let invalid_cursor_payload: serde_json::Value =
        serde_json::from_str(response_body(&invalid_cursor_res)).unwrap();
    assert_eq!(
        invalid_cursor_payload["error"]["code"],
        json!("VALIDATION_ERROR")
    );
}
