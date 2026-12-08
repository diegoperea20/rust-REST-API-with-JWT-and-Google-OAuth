use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::{header, HeaderMap, HeaderValue};
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use crate::config::Config;
use crate::oauth::OAuthClient;
use crate::security::random_urlsafe;
use crate::time::now_epoch;

/// Límites globales del Flask original: `200 per day` y `50 per hour`.
pub const GLOBAL_LIMITS: &[(u64, u32)] = &[(86_400, 200), (3_600, 50)];

pub const SESSION_COOKIE_NAME: &str = "session";
const SESSION_TTL: Duration = Duration::from_secs(3_600);
const AUTH_CODE_TTL_SECS: i64 = 300;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub pool: SqlitePool,
    pub sessions: Arc<SessionStore>,
    pub auth_codes: Arc<AuthCodeStore>,
    pub limiter: Arc<RateLimiter>,
    pub oauth: Arc<OAuthClient>,
}

impl AppState {
    pub fn new(config: Config, pool: SqlitePool) -> Self {
        let oauth = Arc::new(OAuthClient::new(&config));
        let rate_limit_enabled = config.rate_limit_enabled;
        Self {
            config: Arc::new(config),
            pool,
            sessions: Arc::new(SessionStore::new()),
            auth_codes: Arc::new(AuthCodeStore::new()),
            limiter: Arc::new(RateLimiter::new(rate_limit_enabled)),
            oauth,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SessionData {
    pub oauth_state: Option<String>,
    pub oauth_state_time: Option<i64>,
    pub oauth_redirect_uri: Option<String>,
}

struct SessionEntry {
    data: SessionData,
    last_seen: Instant,
}

pub struct SessionStore {
    inner: Mutex<HashMap<String, SessionEntry>>,
}

impl SessionStore {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }

    pub async fn create(&self, data: SessionData) -> String {
        let id = random_urlsafe(32);
        let mut map = self.inner.lock().await;
        cleanup_sessions(&mut map);
        map.insert(
            id.clone(),
            SessionEntry {
                data,
                last_seen: Instant::now(),
            },
        );
        id
    }

    pub async fn get(&self, id: &str) -> Option<SessionData> {
        let mut map = self.inner.lock().await;
        cleanup_sessions(&mut map);
        map.get_mut(id).map(|entry| {
            entry.last_seen = Instant::now();
            entry.data.clone()
        })
    }

    pub async fn remove(&self, id: &str) {
        self.inner.lock().await.remove(id);
    }
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}

fn cleanup_sessions(map: &mut HashMap<String, SessionEntry>) {
    map.retain(|_, entry| entry.last_seen.elapsed() < SESSION_TTL);
}

#[derive(Debug, Clone)]
pub struct AuthCodeEntry {
    pub token: String,
    pub user: Value,
    pub expires_at: i64,
    pub created_at: i64,
}

pub struct AuthCodeStore {
    inner: Mutex<HashMap<String, AuthCodeEntry>>,
}

impl AuthCodeStore {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }

    pub async fn store(&self, code: String, token: String, user: Value) {
        let now = now_epoch();
        let mut map = self.inner.lock().await;
        cleanup_codes(&mut map, now);
        map.insert(
            code,
            AuthCodeEntry {
                token,
                user,
                expires_at: now + AUTH_CODE_TTL_SECS,
                created_at: now,
            },
        );
    }

    /// Recupera y elimina el código: es de un solo uso.
    pub async fn retrieve(&self, code: &str) -> Option<AuthCodeEntry> {
        let now = now_epoch();
        let mut map = self.inner.lock().await;
        cleanup_codes(&mut map, now);
        map.remove(code)
    }

    pub async fn active_count(&self) -> usize {
        self.inner.lock().await.len()
    }
}

impl Default for AuthCodeStore {
    fn default() -> Self {
        Self::new()
    }
}

fn cleanup_codes(map: &mut HashMap<String, AuthCodeEntry>, now: i64) {
    map.retain(|_, entry| entry.expires_at >= now);
}

pub struct RateLimiter {
    enabled: bool,
    inner: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl RateLimiter {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            inner: Mutex::new(HashMap::new()),
        }
    }

    /// Flask-Limiter aplica los límites por defecto a cada endpoint por separado.
    pub async fn check_global(&self, ip: &str, endpoint: &str) -> bool {
        self.check_windows(ip, &format!("global:{endpoint}"), GLOBAL_LIMITS)
            .await
    }

    pub async fn check_route(&self, ip: &str, bucket: &str, limits: &[(u64, u32)]) -> bool {
        self.check_windows(ip, bucket, limits).await
    }

    async fn check_windows(&self, ip: &str, bucket: &str, limits: &[(u64, u32)]) -> bool {
        if !self.enabled {
            return true;
        }

        let now = Instant::now();
        let mut map = self.inner.lock().await;
        let mut allowed = true;

        for (window_secs, max) in limits {
            let key = format!("{bucket}:{window_secs}:{ip}");
            let queue = map.entry(key).or_default();
            let cutoff = now
                .checked_sub(Duration::from_secs(*window_secs))
                .unwrap_or(now);

            while queue.front().is_some_and(|instant| *instant < cutoff) {
                queue.pop_front();
            }

            if queue.len() >= *max as usize {
                allowed = false;
                continue;
            }

            queue.push_back(now);
        }

        if map.len() > 20_000 {
            map.retain(|_, queue| !queue.is_empty());
        }

        allowed
    }
}

/// IP del cliente. Solo confía en cabeceras de proxy si `TRUST_PROXY=true`.
pub fn client_ip(headers: &HeaderMap, addr: SocketAddr, trust_proxy: bool) -> String {
    if trust_proxy {
        if let Some(value) = headers
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok())
        {
            if let Some(first) = value
                .split(',')
                .map(str::trim)
                .find(|part| !part.is_empty())
            {
                return first.to_string();
            }
        }

        if let Some(value) = headers
            .get("x-real-ip")
            .and_then(|value| value.to_str().ok())
        {
            let value = value.trim();
            if !value.is_empty() {
                return value.to_string();
            }
        }
    }

    addr.ip().to_string()
}

pub fn read_session_cookie(headers: &HeaderMap) -> Option<String> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(raw) = value.to_str() else {
            continue;
        };

        for pair in raw.split(';') {
            let mut parts = pair.trim().splitn(2, '=');
            let Some(name) = parts.next() else {
                continue;
            };
            let Some(value) = parts.next() else {
                continue;
            };

            if name == SESSION_COOKIE_NAME && !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }

    None
}

pub fn session_set_cookie(id: &str) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE_NAME}={id}; Path=/; HttpOnly; SameSite=Lax; Max-Age=3600"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("session="))
}

pub fn session_clear_cookie() -> HeaderValue {
    HeaderValue::from_static(
        "session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0; \
         Expires=Thu, 01 Jan 1970 00:00:00 GMT",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[tokio::test]
    async fn rate_limiter_blocks_after_the_limit() {
        let limiter = RateLimiter::new(true);
        let limits = [(60, 3)];
        assert!(limiter.check_route("1.1.1.1", "test", &limits).await);
        assert!(limiter.check_route("1.1.1.1", "test", &limits).await);
        assert!(limiter.check_route("1.1.1.1", "test", &limits).await);
        assert!(!limiter.check_route("1.1.1.1", "test", &limits).await);
        assert!(limiter.check_route("2.2.2.2", "test", &limits).await);
    }

    #[tokio::test]
    async fn disabled_rate_limiter_always_allows() {
        let limiter = RateLimiter::new(false);
        for _ in 0..1000 {
            assert!(limiter.check_route("1.1.1.1", "test", &[(60, 1)]).await);
        }
    }

    #[test]
    fn session_cookie_is_parsed() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("other=1; session=abc123; x=y"),
        );
        assert_eq!(read_session_cookie(&headers).as_deref(), Some("abc123"));
    }

    #[tokio::test]
    async fn auth_codes_are_one_time_use() {
        let store = AuthCodeStore::new();
        store
            .store("code".into(), "token".into(), Value::Null)
            .await;
        assert!(store.retrieve("code").await.is_some());
        assert!(store.retrieve("code").await.is_none());
    }
}
