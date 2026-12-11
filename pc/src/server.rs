//! HTTP 服务：只暴露 `/v1/hello` 与 `/v1/arena` 两个路由（协议 v1）。
//!
//! - 绑定 `0.0.0.0`（IPv4），但**只接受私网来源**，其余一律 403；
//! - 除 `/v1/hello` 外都要求 `Authorization: Bearer <4 位配对密钥>`，用常量时间比较；
//! - 密钥错误按来源限速（见 [`crate::ratelimit`]），超限返回 429 与 `Retry-After`；
//! - 不开 CORS；错误响应也是 JSON（204 除外，它没有响应体）。

use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use serde::Serialize;
use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::watch;

use crate::hub::Hub;
use crate::net::is_private_source;
use crate::ratelimit::{FailureCounts, FailureLimiter, SOURCE_FAILURE_LIMIT, TOTAL_FAILURE_LIMIT};
use crate::snapshot::SnapshotState;
use crate::token;
use crate::ui;
use crate::{APP_NAME, PROTOCOL, VERSION};

/// `wait` 的默认值（秒）。
pub const DEFAULT_WAIT_SECS: u64 = 25;
/// `wait` 的上限（秒），服务端 clamp。
pub const MAX_WAIT_SECS: u64 = 30;

/// 路由用到的共享状态。
pub struct ServerConfig {
    /// 客户端必须带来的 4 位配对密钥。
    pub token: String,
    /// `/v1/hello` 与配对信息里的主机名。
    pub name: String,
    /// 快照状态（长轮询靠它唤醒）。
    pub hub: Arc<Hub>,
    /// 密钥错误的失败限速。
    limiter: Mutex<FailureLimiter>,
}

impl std::fmt::Debug for ServerConfig {
    /// 密钥不打印（避免出现在日志 / panic 信息里）。
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ServerConfig")
            .field("token", &"<redacted>")
            .field("name", &self.name)
            .field("hub", &self.hub)
            .finish()
    }
}

impl ServerConfig {
    pub fn new(token: String, name: String, hub: Arc<Hub>) -> Arc<Self> {
        Arc::new(Self {
            token,
            name,
            hub,
            limiter: Mutex::new(FailureLimiter::new()),
        })
    }

    /// 这个来源是否已被限速；`Some(还要等几秒)` 表示直接拒绝。
    fn rate_limited(&self, source: IpAddr) -> Option<u64> {
        self.limiter
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .check(source, Instant::now())
    }

    /// 记一次密钥错误，并在终端提示（4 位密钥值得让用户看见谁在试）。
    fn record_failure(&self, source: IpAddr) {
        let counts = self
            .limiter
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .record_failure(source, Instant::now());
        report_failure(source, counts);
    }
}

/// 终端里的一句话：谁试错了、第几次、是否已经限速。
fn report_failure(source: IpAddr, counts: FailureCounts) {
    ui::warn(format!(
        "[bridge] 来自 {source} 的配对密钥错误（{} 秒内第 {} 次）",
        crate::ratelimit::FAILURE_WINDOW.as_secs(),
        counts.source
    ));
    if counts.source == SOURCE_FAILURE_LIMIT {
        ui::warn("         这个来源已被限速，暂时不再接受它的请求。");
    }
    if counts.total == TOTAL_FAILURE_LIMIT {
        ui::warn("         所有来源合计失败次数已达上限，暂时不再接受任何请求。");
    }
}

/// `/v1/arena` 的查询参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArenaQuery {
    /// 客户端已知的 `rev`；不带或空值表示「立刻给我当前快照」。
    pub rev: Option<u64>,
    /// 挂起等待的秒数（已 clamp 到 [`MAX_WAIT_SECS`]）。
    pub wait: u64,
}

/// 查询参数错误（对应 400）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryError {
    InvalidRev,
    InvalidWait,
    Duplicate,
}

/// 解析 `/v1/arena` 的查询串（纯函数）。
///
/// - 未知参数忽略（向前兼容）；
/// - `rev=` / `wait=` 空值按「没带」处理；
/// - `wait` 超过 [`MAX_WAIT_SECS`] 时 clamp，不报错；
/// - 同一个参数出现两次、非数字、负数、溢出都算非法。
pub fn parse_arena_query(raw: Option<&str>) -> Result<ArenaQuery, QueryError> {
    let mut rev: Option<u64> = None;
    let mut wait: Option<u64> = None;
    let mut seen_rev = false;
    let mut seen_wait = false;

    for pair in raw.unwrap_or("").split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "rev" => {
                if seen_rev {
                    return Err(QueryError::Duplicate);
                }
                seen_rev = true;
                if !value.is_empty() {
                    rev = Some(value.parse().map_err(|_| QueryError::InvalidRev)?);
                }
            }
            "wait" => {
                if seen_wait {
                    return Err(QueryError::Duplicate);
                }
                seen_wait = true;
                if !value.is_empty() {
                    wait = Some(value.parse().map_err(|_| QueryError::InvalidWait)?);
                }
            }
            _ => {}
        }
    }

    Ok(ArenaQuery {
        rev,
        wait: wait.unwrap_or(DEFAULT_WAIT_SECS).min(MAX_WAIT_SECS),
    })
}

/// 拿到查询参数后要做什么（纯函数）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArenaDecision {
    /// 立刻返回当前快照（200）。
    Snapshot,
    /// `rev` 一致且 `wait == 0`：没有可等的，立刻 204。
    Timeout,
    /// `rev` 一致：挂起等待变化，最多这么久。
    Wait(Duration),
}

/// 决定是立刻返回还是挂起（纯函数）。
pub fn decide(current_rev: u64, query: &ArenaQuery) -> ArenaDecision {
    match query.rev {
        // 客户端已经拿到这一版：等变化。
        Some(rev) if rev == current_rev => {
            if query.wait == 0 {
                ArenaDecision::Timeout
            } else {
                ArenaDecision::Wait(Duration::from_secs(query.wait))
            }
        }
        // 不带 `rev`，或者 `rev` 与当前不同（包括客户端拿着别的桥的 rev）：立刻给快照。
        _ => ArenaDecision::Snapshot,
    }
}

/// `/v1/hello` 的响应体。
#[derive(Debug, Serialize)]
pub struct HelloBody<'a> {
    pub app: &'a str,
    pub protocol: u32,
    pub version: &'a str,
    pub name: &'a str,
}

/// `/v1/hello` 的响应体（JSON 文本）。
pub fn hello_json(name: &str) -> String {
    serde_json::to_string(&HelloBody {
        app: APP_NAME,
        protocol: PROTOCOL,
        version: VERSION,
        name,
    })
    .expect("hello 序列化不会失败")
}

/// 构造路由。
pub fn router(config: Arc<ServerConfig>) -> Router {
    Router::new()
        .route("/v1/hello", get(hello).fallback(method_not_allowed))
        .route("/v1/arena", get(arena).fallback(method_not_allowed))
        .fallback(not_found)
        .with_state(config)
}

async fn hello(
    State(config): State<Arc<ServerConfig>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if !is_private_source(peer.ip()) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden_source",
            "来源不是私网地址",
        );
    }
    json(StatusCode::OK, hello_json(&config.name))
}

async fn arena(
    State(config): State<Arc<ServerConfig>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    RawQuery(raw_query): RawQuery,
) -> Response {
    if !is_private_source(peer.ip()) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden_source",
            "来源不是私网地址",
        );
    }
    // 校验顺序：来源 → 限速 → 密钥 → 参数。被限速的请求不计入失败次数。
    if let Some(retry_after) = config.rate_limited(peer.ip()) {
        return too_many_requests(retry_after);
    }
    let provided = bearer_token(&headers);
    if !provided.is_some_and(|provided| token::token_matches(&config.token, provided)) {
        config.record_failure(peer.ip());
        return error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "缺少或错误的配对密钥",
        );
    }
    let query = match parse_arena_query(raw_query.as_deref()) {
        Ok(query) => query,
        Err(err) => {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_parameter",
                query_error_message(&err),
            );
        }
    };

    let mut receiver = config.hub.subscribe();
    // `borrow_and_update` 把当前版本标记为「已看到」，之后的 `changed()` 只会
    // 因为**新的**变化返回。
    let current = receiver.borrow_and_update().clone();

    match decide(current.rev(), &query) {
        ArenaDecision::Snapshot => snapshot(&current),
        ArenaDecision::Timeout => no_content(),
        ArenaDecision::Wait(timeout) => wait_for_change(receiver, &current, timeout).await,
    }
}

/// 挂起到状态真的变了（`rev` 不同）、等待超时或发送端关闭。
///
/// 发布方可能做一次空更新（内容没变），订阅者照样会被唤醒，所以唤醒后要比较
/// `rev`：一样就接着等，不能把同一份快照再发一遍。
async fn wait_for_change(
    mut receiver: watch::Receiver<SnapshotState>,
    current: &SnapshotState,
    timeout: Duration,
) -> Response {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        match tokio::time::timeout_at(deadline, receiver.changed()).await {
            Ok(Ok(())) => {
                let latest = receiver.borrow().clone();
                if latest.rev() != current.rev() {
                    return snapshot(&latest);
                }
            }
            // 发送端没了（程序正在退出）：把最后一份快照给它，别让客户端干等。
            Ok(Err(_)) => return snapshot(current),
            Err(_) => return no_content(),
        }
    }
}

async fn method_not_allowed() -> Response {
    error(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "只支持 GET",
    )
}

async fn not_found() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "not_found",
        "只有 /v1/hello 与 /v1/arena",
    )
}

/// 从请求头里取 Bearer 密钥。
fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?;
    token::parse_bearer(value.to_str().ok()?)
}

fn query_error_message(err: &QueryError) -> &'static str {
    match err {
        QueryError::InvalidRev => "rev 必须是 0 或更大的整数",
        QueryError::InvalidWait => "wait 必须是 0 或更大的整数",
        QueryError::Duplicate => "同一个参数只能出现一次",
    }
}

fn snapshot(state: &SnapshotState) -> Response {
    json(StatusCode::OK, state.to_wire().to_json())
}

fn json(status: StatusCode, body: String) -> Response {
    let mut response = Response::new(axum::body::Body::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    let body = serde_json::json!({ "error": code, "message": message }).to_string();
    json(status, body)
}

/// 失败次数过多：带 `Retry-After`（秒）的 429。
fn too_many_requests(retry_after: u64) -> Response {
    let mut response = error(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_requests",
        "失败次数过多，请稍后再试",
    );
    if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

fn no_content() -> Response {
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// 绑定 `0.0.0.0`：先试首选端口，被占用时回退到系统分配的随机端口。
///
/// 返回监听器与**实际端口**（mDNS 与终端里打印的地址都用它）。
pub async fn bind_listener(preferred: u16) -> io::Result<(TcpListener, u16)> {
    let socket = TcpSocket::new_v4()?;
    let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, preferred));
    match socket.bind(address) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => {
            socket.bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))?;
        }
        Err(err) => return Err(err),
    }
    let listener = socket.listen(1024)?;
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}

/// 在给定监听器上跑服务（直到出错或被取消）。
pub async fn serve(listener: TcpListener, app: Router) -> io::Result<()> {
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
}

/// 跑服务直到 `shutdown` 完成（或服务自身出错）。
///
/// 不做「等所有长轮询结束」的优雅关闭：Ctrl+C 之后挂起的请求直接断开，
/// 客户端会按 SKILL.md 的退避策略重连。
pub async fn serve_until_shutdown(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    tokio::select! {
        result = serve(listener, app) => result,
        _ = shutdown => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(raw: &str) -> ArenaQuery {
        parse_arena_query(Some(raw)).expect("应当合法")
    }

    #[test]
    fn defaults_when_no_query() {
        assert_eq!(
            parse_arena_query(None).expect("合法"),
            ArenaQuery {
                rev: None,
                wait: 25
            }
        );
        assert_eq!(
            parse_arena_query(Some("")).expect("合法"),
            ArenaQuery {
                rev: None,
                wait: 25
            }
        );
    }

    #[test]
    fn parses_rev_and_wait() {
        assert_eq!(
            query("rev=12"),
            ArenaQuery {
                rev: Some(12),
                wait: 25
            }
        );
        assert_eq!(
            query("rev=12&wait=5"),
            ArenaQuery {
                rev: Some(12),
                wait: 5
            }
        );
        assert_eq!(query("wait=0"), ArenaQuery { rev: None, wait: 0 });
    }

    #[test]
    fn empty_values_mean_absent() {
        assert_eq!(
            query("rev=&wait="),
            ArenaQuery {
                rev: None,
                wait: 25
            }
        );
    }

    #[test]
    fn wait_is_clamped_to_maximum() {
        assert_eq!(query("wait=30").wait, 30);
        assert_eq!(query("wait=31").wait, MAX_WAIT_SECS);
        assert_eq!(query("wait=99999").wait, MAX_WAIT_SECS);
        assert_eq!(query("wait=18446744073709551615").wait, MAX_WAIT_SECS);
    }

    #[test]
    fn rejects_invalid_values() {
        for raw in [
            "rev=abc",
            "rev=-1",
            "rev=1.5",
            "rev=99999999999999999999999",
        ] {
            assert_eq!(
                parse_arena_query(Some(raw)),
                Err(QueryError::InvalidRev),
                "{raw}"
            );
        }
        for raw in ["wait=soon", "wait=-5"] {
            assert_eq!(
                parse_arena_query(Some(raw)),
                Err(QueryError::InvalidWait),
                "{raw}"
            );
        }
    }

    #[test]
    fn rejects_duplicates_but_ignores_unknown_keys() {
        assert_eq!(
            parse_arena_query(Some("rev=1&rev=2")),
            Err(QueryError::Duplicate)
        );
        assert_eq!(
            parse_arena_query(Some("wait=1&wait=2")),
            Err(QueryError::Duplicate)
        );
        assert_eq!(
            query("foo=bar&rev=3"),
            ArenaQuery {
                rev: Some(3),
                wait: 25
            }
        );
    }

    #[test]
    fn decide_returns_snapshot_when_rev_missing_or_stale() {
        let same = ArenaQuery {
            rev: Some(7),
            wait: 5,
        };
        assert_eq!(
            decide(7, &same),
            ArenaDecision::Wait(Duration::from_secs(5))
        );
        assert_eq!(decide(8, &same), ArenaDecision::Snapshot);
        assert_eq!(decide(1, &same), ArenaDecision::Snapshot);

        let none = ArenaQuery { rev: None, wait: 5 };
        assert_eq!(decide(7, &none), ArenaDecision::Snapshot);
    }

    #[test]
    fn decide_with_zero_wait_times_out_immediately() {
        let query = ArenaQuery {
            rev: Some(7),
            wait: 0,
        };
        assert_eq!(decide(7, &query), ArenaDecision::Timeout);
    }

    #[test]
    fn hello_body_matches_protocol() {
        let json = hello_json("My-PC");
        assert_eq!(
            json,
            format!(
                r#"{{"app":"wows-insight-bridge","protocol":1,"version":"{VERSION}","name":"My-PC"}}"#
            )
        );
    }

    #[test]
    fn hello_body_escapes_name() {
        assert!(hello_json("a\"b").contains(r#""name":"a\"b""#));
    }
}
