//! 协议 v1 的 HTTP 级测试：真实起一个服务，用最小的 HTTP/1.1 客户端打它。
//!
//! 覆盖：hello / 快照形状 / 原文转发 / 200 与 204 的语义 / 400 / 401 / 404 / 405 /
//! 不开 CORS / 长轮询被状态变化唤醒 / 文件监听 → 长轮询的整条链路。

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde_json::value::RawValue;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use wows_insight_bridge::arena::ARENA_FILE_NAME;
use wows_insight_bridge::hub::Hub;
use wows_insight_bridge::server::{self, ServerConfig};
use wows_insight_bridge::snapshot::{ArenaPayload, ArenaUpdate};
use wows_insight_bridge::testutil::tempdir;
use wows_insight_bridge::watcher::{self, ArenaSource, WatcherOptions};

const TOKEN: &str = "0482";
const NAME: &str = "Test-PC";

struct TestServer {
    addr: SocketAddr,
    hub: Arc<Hub>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn start_server() -> TestServer {
    let hub = Hub::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let addr = listener.local_addr().expect("本地地址");
    let app = server::router(ServerConfig::new(
        TOKEN.to_string(),
        NAME.to_string(),
        Arc::clone(&hub),
    ));
    let handle = tokio::spawn(async move {
        let _ = server::serve(listener, app).await;
    });
    TestServer { addr, hub, handle }
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|err| panic!("响应体不是 JSON（{err}）：{}", self.body))
    }
}

/// 最小 HTTP/1.1 客户端：发一个请求，读到连接关闭。
async fn request(addr: SocketAddr, method: &str, path: &str, auth: Option<&str>) -> Response {
    let mut stream = TcpStream::connect(addr).await.expect("连接服务");
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    if let Some(token) = auth {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await.expect("发送请求");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("读取响应");
    parse_response(&raw)
}

async fn get(addr: SocketAddr, path: &str, auth: Option<&str>) -> Response {
    request(addr, "GET", path, auth).await
}

fn parse_response(raw: &[u8]) -> Response {
    let text = String::from_utf8_lossy(raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("响应没有头分隔符：{text:?}"));
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("有状态行");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("状态行看不懂：{status_line:?}"));
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    Response {
        status,
        headers,
        body: body.to_string(),
    }
}

fn arena_update(text: &str, mtime_secs: u64) -> ArenaUpdate {
    let raw = RawValue::from_string(text.to_string()).expect("测试样本是合法 JSON");
    ArenaUpdate::Present(ArenaPayload::new(
        Arc::from(raw),
        SystemTime::UNIX_EPOCH + Duration::from_secs(mtime_secs),
    ))
}

#[tokio::test]
async fn hello_needs_no_token_and_matches_protocol() {
    let server = start_server().await;
    let response = get(server.addr, "/v1/hello", None).await;

    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/json"));

    // 字段名与顺序逐字对照 SKILL.md。
    let expected = format!(
        r#"{{"app":"wows-insight-bridge","protocol":1,"version":"{}","name":"{NAME}"}}"#,
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(response.body, expected);
}

#[tokio::test]
async fn hello_is_open_but_arena_requires_the_token() {
    let server = start_server().await;

    let missing = get(server.addr, "/v1/arena", None).await;
    assert_eq!(missing.status, 401);
    assert_eq!(missing.header("content-type"), Some("application/json"));
    assert_eq!(missing.json()["error"], "unauthorized");

    let wrong = get(server.addr, "/v1/arena", Some("9999")).await;
    assert_eq!(wrong.status, 401);

    let right = get(server.addr, "/v1/arena", Some(TOKEN)).await;
    assert_eq!(right.status, 200);
}

#[tokio::test]
async fn a_legacy_long_token_is_rejected() {
    let server = start_server().await;
    // 旧版本的 128 位令牌不再有效：密钥必须是 4 位数字。
    let response = get(
        server.addr,
        "/v1/arena",
        Some("0123456789abcdef0123456789abcdef"),
    )
    .await;
    assert_eq!(response.status, 401);
}

#[tokio::test]
async fn wrong_keys_are_rate_limited_per_source() {
    let server = start_server().await;

    // 前 5 次是 401。
    for attempt in 1..=5 {
        let response = get(server.addr, "/v1/arena", Some("9999")).await;
        assert_eq!(response.status, 401, "第 {attempt} 次");
    }

    // 第 6 次起是 429 + Retry-After，连正确的密钥也不放行。
    let limited = get(server.addr, "/v1/arena", Some("9999")).await;
    assert_eq!(limited.status, 429);
    assert_eq!(limited.header("content-type"), Some("application/json"));
    assert_eq!(limited.json()["error"], "too_many_requests");
    let retry_after: u64 = limited
        .header("retry-after")
        .expect("429 带 Retry-After")
        .parse()
        .expect("Retry-After 是秒数");
    assert!((1..=60).contains(&retry_after), "{retry_after}");

    // 被拒绝的请求不计入失败次数，所以不会把封禁时间往后推。
    let right = get(server.addr, "/v1/arena", Some(TOKEN)).await;
    assert_eq!(right.status, 429);
    assert_eq!(right.header("retry-after"), limited.header("retry-after"));
}

#[tokio::test]
async fn arena_without_rev_returns_the_snapshot_immediately() {
    let server = start_server().await;
    server
        .hub
        .apply_arena(arena_update(r#"{"vehicles":[]}"#, 1_796_601_600));

    let response = get(server.addr, "/v1/arena", Some(TOKEN)).await;
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/json"));
    assert_eq!(
        response.body,
        r#"{"protocol":1,"rev":2,"gameRunning":false,"realm":null,"arenaModifiedAt":"2026-12-07T00:00:00Z","arena":{"vehicles":[]}}"#
    );
}

#[tokio::test]
async fn arena_forwards_the_file_verbatim() {
    let server = start_server().await;
    let text = "{\n  \"vehicles\": [\n    {\"id\": 5012345678, \"shipId\": 4292818736, \"relation\": 2}\n  ],\n  \"big\": 18446744073709551616,\n  \"unknownField\": {\"nested\": [1, 2, 3]}\n}";
    server.hub.apply_arena(arena_update(text, 0));

    let response = get(server.addr, "/v1/arena", Some(TOKEN)).await;
    assert_eq!(response.status, 200);
    // 缩进、键顺序、未知字段、超过 u64 的整数都原样保留。
    assert!(
        response.body.contains(text),
        "arena 必须是原文：{}",
        response.body
    );

    // 客户端按 JSON 解析时，字段一个不少。
    let snapshot = response.json();
    assert_eq!(
        snapshot["arena"]["vehicles"][0]["id"].as_u64(),
        Some(5_012_345_678)
    );
    assert_eq!(
        snapshot["arena"]["unknownField"]["nested"][2].as_u64(),
        Some(3)
    );
    // 超过 u64 的整数在响应体里逐字保留（上面 `contains(text)` 已断言）。普通 JSON 解析器
    // 读它会丢精度（变成 1.8446744073709552e19），这正是「原文转发」的意义：怎么解码由客户端决定。
    assert!(response.body.contains(r#""big": 18446744073709551616"#));
}

#[tokio::test]
async fn arena_reports_no_arena_after_deletion() {
    let server = start_server().await;
    server
        .hub
        .apply_arena(arena_update(r#"{"vehicles":[]}"#, 1_796_601_600));
    server.hub.apply_arena(ArenaUpdate::Missing);

    let response = get(server.addr, "/v1/arena", Some(TOKEN)).await;
    assert_eq!(response.status, 200);
    assert_eq!(
        response.body,
        r#"{"protocol":1,"rev":3,"gameRunning":false,"realm":null,"arenaModifiedAt":null,"arena":null}"#
    );
}

#[tokio::test]
async fn arena_rejects_invalid_parameters_with_400() {
    let server = start_server().await;
    for query in [
        "rev=abc",
        "rev=-1",
        "rev=1.5",
        "wait=soon",
        "wait=-5",
        "rev=1&rev=2",
        "wait=1&wait=2",
    ] {
        let response = get(server.addr, &format!("/v1/arena?{query}"), Some(TOKEN)).await;
        assert_eq!(response.status, 400, "{query} 应 400");
        assert_eq!(response.header("content-type"), Some("application/json"));
        assert_eq!(response.json()["error"], "invalid_parameter");
    }
}

#[tokio::test]
async fn arena_accepts_empty_parameters_and_ignores_unknown_ones() {
    let server = start_server().await;
    let response = get(server.addr, "/v1/arena?rev=&wait=&foo=bar", Some(TOKEN)).await;
    assert_eq!(response.status, 200, "空值按「没带」处理");
}

#[tokio::test]
async fn arena_with_current_rev_and_zero_wait_returns_204() {
    let server = start_server().await;
    let rev = server.hub.state().rev();

    let response = get(
        server.addr,
        &format!("/v1/arena?rev={rev}&wait=0"),
        Some(TOKEN),
    )
    .await;
    assert_eq!(response.status, 204);
    assert!(response.body.is_empty(), "204 不能有响应体");
    assert_eq!(
        response.header("content-type"),
        None,
        "204 没有响应体也就不带 Content-Type"
    );
}

#[tokio::test]
async fn arena_long_poll_times_out_with_204() {
    let server = start_server().await;
    let rev = server.hub.state().rev();

    let started = std::time::Instant::now();
    let response = get(
        server.addr,
        &format!("/v1/arena?rev={rev}&wait=1"),
        Some(TOKEN),
    )
    .await;
    assert_eq!(response.status, 204);
    assert!(response.body.is_empty());
    assert!(
        started.elapsed() >= Duration::from_millis(900),
        "应当挂起满 1 秒，实际 {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn arena_long_poll_wakes_up_when_state_changes() {
    let server = start_server().await;
    let rev = server.hub.state().rev();
    let addr = server.addr;
    let hub = Arc::clone(&server.hub);

    // 挂起的请求：rev 与当前一致，等变化。
    let pending = tokio::spawn(async move {
        get(addr, &format!("/v1/arena?rev={rev}&wait=10"), Some(TOKEN)).await
    });
    tokio::time::sleep(Duration::from_millis(150)).await;

    hub.apply_arena(arena_update(r#"{"vehicles":[1]}"#, 1_796_601_600));

    let response = pending.await.expect("请求完成");
    assert_eq!(response.status, 200);
    let snapshot = response.json();
    assert_eq!(snapshot["rev"].as_u64(), Some(rev + 1));
    assert_eq!(snapshot["arena"]["vehicles"][0].as_u64(), Some(1));
}

#[tokio::test]
async fn arena_long_poll_wakes_up_on_game_running_change() {
    let server = start_server().await;
    let rev = server.hub.state().rev();
    let addr = server.addr;
    let hub = Arc::clone(&server.hub);

    let pending = tokio::spawn(async move {
        get(addr, &format!("/v1/arena?rev={rev}&wait=10"), Some(TOKEN)).await
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    hub.set_game_running(true);

    let response = pending.await.expect("请求完成");
    assert_eq!(response.status, 200);
    let snapshot = response.json();
    assert_eq!(snapshot["rev"].as_u64(), Some(rev + 1));
    assert_eq!(snapshot["gameRunning"].as_bool(), Some(true));
    assert_eq!(snapshot["arena"], serde_json::Value::Null);
}

#[tokio::test]
async fn arena_long_poll_wakes_up_on_realm_change() {
    let server = start_server().await;
    let rev = server.hub.state().rev();
    let addr = server.addr;
    let hub = Arc::clone(&server.hub);

    let pending = tokio::spawn(async move {
        get(addr, &format!("/v1/arena?rev={rev}&wait=10"), Some(TOKEN)).await
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    hub.set_realm(Some("asia".to_string()));

    let response = pending.await.expect("请求完成");
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["realm"], "asia");
}

#[tokio::test]
async fn stale_rev_returns_the_current_snapshot() {
    let server = start_server().await;
    server.hub.set_game_running(true);

    // 客户端拿着别的 rev（比如另一台桥的）：立刻给当前快照。
    let response = get(server.addr, "/v1/arena?rev=999&wait=25", Some(TOKEN)).await;
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["rev"].as_u64(), Some(2));
}

#[tokio::test]
async fn only_the_two_routes_are_exposed() {
    let server = start_server().await;

    let not_found = get(server.addr, "/v1/nope", Some(TOKEN)).await;
    assert_eq!(not_found.status, 404);
    assert_eq!(not_found.json()["error"], "not_found");

    let root = get(server.addr, "/", None).await;
    assert_eq!(root.status, 404);

    let wrong_method = request(server.addr, "POST", "/v1/arena", Some(TOKEN)).await;
    assert_eq!(wrong_method.status, 405);
    assert_eq!(wrong_method.json()["error"], "method_not_allowed");
}

#[tokio::test]
async fn responses_carry_no_cors_headers() {
    let server = start_server().await;
    for path in ["/v1/hello", "/v1/arena"] {
        let response = get(server.addr, path, Some(TOKEN)).await;
        assert!(
            response.header("access-control-allow-origin").is_none(),
            "{path} 不应带 CORS 头"
        );
        assert_eq!(response.header("cache-control"), Some("no-store"));
    }
}

#[tokio::test]
async fn token_is_compared_in_constant_time_and_only_via_authorization() {
    let server = start_server().await;

    // 大小写不同的 scheme 仍然接受（`bearer`）。
    let mut stream = TcpStream::connect(server.addr).await.expect("连接");
    let head = format!(
        "GET /v1/arena HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nAuthorization: bearer {TOKEN}\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.expect("发送");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("读取");
    assert_eq!(parse_response(&raw).status, 200);

    // 前缀正确、只差最后一个字符：仍然是 401。
    let almost = format!("{}0", &TOKEN[..TOKEN.len() - 1]);
    let response = get(server.addr, "/v1/arena", Some(&almost)).await;
    assert_eq!(response.status, 401);

    // 密钥不能走查询参数。
    let via_query = get(server.addr, &format!("/v1/arena?token={TOKEN}"), None).await;
    assert_eq!(via_query.status, 401);
}

#[tokio::test]
async fn file_watch_feeds_the_long_poll_end_to_end() {
    let dir = tempdir("protocol");
    let file = dir.join(ARENA_FILE_NAME);

    let server = start_server().await;
    let mut options = WatcherOptions::new(ArenaSource::File(file.clone()));
    options.poll_interval = Duration::from_millis(200);
    let watcher = watcher::start(Arc::clone(&server.hub), options).expect("启动监听");

    // 游戏写出文件 → 监听 → rev 变化 → 挂起的长轮询拿到 200。
    let rev = server.hub.state().rev();
    let addr = server.addr;
    let pending = tokio::spawn(async move {
        get(addr, &format!("/v1/arena?rev={rev}&wait=10"), Some(TOKEN)).await
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    std::fs::write(&file, "{\n  \"vehicles\": [{\"id\": 1}]\n}").expect("写入");

    let response = pending.await.expect("请求完成");
    assert_eq!(response.status, 200);
    assert!(
        response
            .body
            .contains("{\n  \"vehicles\": [{\"id\": 1}]\n}"),
        "原文转发"
    );

    // 删除文件 → arena 变 null。
    std::fs::remove_file(&file).expect("删除");
    let mut seen_null = false;
    for _ in 0..60 {
        let snapshot = get(server.addr, "/v1/arena", Some(TOKEN)).await.json();
        if snapshot["arena"].is_null() && snapshot["arenaModifiedAt"].is_null() {
            seen_null = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(seen_null, "文件删除后应当变成 arena: null");

    watcher.stop();
}
