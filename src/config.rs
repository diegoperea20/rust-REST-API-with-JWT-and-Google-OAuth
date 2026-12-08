use std::env;
use std::time::Duration;

use thiserror::Error;

pub const DEFAULT_SECRET_KEY: &str = "dev-secret-key-change-in-production";
pub const DEFAULT_JWT_SECRET: &str = "dev-jwt-secret-change-in-production";
pub const DEFAULT_DATABASE_URL: &str = "sqlite:///app.db";
pub const DEFAULT_CORS_ORIGIN: &str = "http://localhost:3000";
pub const GOOGLE_DISCOVERY_URL: &str =
    "https://accounts.google.com/.well-known/openid-configuration";

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("valor inválido para {name}: {value}")]
    InvalidValue { name: &'static str, value: String },
}

#[derive(Clone, Debug)]
pub struct Config {
    pub secret_key: String,
    pub jwt_secret: String,
    pub jwt_expires_secs: i64,
    pub database_url: String,
    pub google_client_id: Option<String>,
    pub google_client_secret: Option<String>,
    pub google_discovery_url: String,
    pub cors_origins: Vec<String>,
    pub frontend_url: String,
    pub public_base_url: Option<String>,
    pub bind_addr: String,
    pub port: u16,
    pub rate_limit_enabled: bool,
    pub trust_proxy: bool,
    pub oauth_timeout: Duration,
}

impl Config {
    /// Carga `.env` (sin sobrescribir variables ya presentes) y valida la configuración.
    pub fn from_env() -> Result<Self, ConfigError> {
        let _ = dotenvy::dotenv();

        let secret_key = non_empty(env::var("SECRET_KEY").ok()).unwrap_or_else(|| {
            tracing::warn!(
                "SECRET_KEY no configurada; usando el valor de desarrollo. \
                 Cámbiala en producción."
            );
            DEFAULT_SECRET_KEY.to_string()
        });

        let jwt_secret = non_empty(env::var("JWT_SECRET_KEY").ok()).unwrap_or_else(|| {
            tracing::warn!(
                "JWT_SECRET_KEY no configurada; usando el valor de desarrollo. \
                 Cámbiala en producción."
            );
            DEFAULT_JWT_SECRET.to_string()
        });

        let jwt_expires_secs = match non_empty(env::var("JWT_ACCESS_TOKEN_EXPIRES").ok()) {
            Some(value) => value
                .parse::<i64>()
                .map_err(|_| ConfigError::InvalidValue {
                    name: "JWT_ACCESS_TOKEN_EXPIRES",
                    value,
                })?,
            None => 3600,
        };

        let database_url =
            non_empty(env::var("DATABASE_URL").ok()).unwrap_or_else(|| DEFAULT_DATABASE_URL.into());

        let cors_origins = parse_origins(
            non_empty(env::var("CORS_ORIGINS").ok()).unwrap_or_else(|| DEFAULT_CORS_ORIGIN.into()),
        );
        if cors_origins.is_empty() {
            return Err(ConfigError::InvalidValue {
                name: "CORS_ORIGINS",
                value: String::new(),
            });
        }

        let frontend_url =
            non_empty(env::var("FRONTEND_URL").ok()).unwrap_or_else(|| cors_origins[0].clone());

        let public_base_url = non_empty(env::var("PUBLIC_BASE_URL").ok())
            .map(|value| value.trim_end_matches('/').to_string());

        let bind_addr = non_empty(env::var("BIND_ADDR").ok()).unwrap_or_else(|| "0.0.0.0".into());

        let port = match non_empty(env::var("PORT").ok()) {
            Some(value) => value
                .parse::<u16>()
                .map_err(|_| ConfigError::InvalidValue {
                    name: "PORT",
                    value,
                })?,
            None => 5000,
        };

        let rate_limit_enabled = match non_empty(env::var("RATE_LIMIT_ENABLED").ok()) {
            Some(value) => parse_bool(&value).ok_or(ConfigError::InvalidValue {
                name: "RATE_LIMIT_ENABLED",
                value,
            })?,
            None => true,
        };

        let trust_proxy = match non_empty(env::var("TRUST_PROXY").ok()) {
            Some(value) => parse_bool(&value).ok_or(ConfigError::InvalidValue {
                name: "TRUST_PROXY",
                value,
            })?,
            None => false,
        };

        let oauth_timeout_secs = match non_empty(env::var("OAUTH_HTTP_TIMEOUT_SECS").ok()) {
            Some(value) => value
                .parse::<u64>()
                .map_err(|_| ConfigError::InvalidValue {
                    name: "OAUTH_HTTP_TIMEOUT_SECS",
                    value,
                })?,
            None => 10,
        };

        Ok(Self {
            secret_key,
            jwt_secret,
            jwt_expires_secs,
            database_url,
            google_client_id: non_empty(env::var("GOOGLE_CLIENT_ID").ok()),
            google_client_secret: non_empty(env::var("GOOGLE_CLIENT_SECRET").ok()),
            google_discovery_url: non_empty(env::var("GOOGLE_DISCOVERY_URL").ok())
                .unwrap_or_else(|| GOOGLE_DISCOVERY_URL.into()),
            cors_origins,
            frontend_url,
            public_base_url,
            bind_addr,
            port,
            rate_limit_enabled,
            trust_proxy,
            oauth_timeout: Duration::from_secs(oauth_timeout_secs.max(1)),
        })
    }

    /// Configuración determinista para tests: sin rate limit y sin OAuth real.
    pub fn for_tests(database_url: impl Into<String>) -> Self {
        Self {
            secret_key: "test-secret".into(),
            jwt_secret: "test-jwt-secret".into(),
            jwt_expires_secs: 3600,
            database_url: database_url.into(),
            google_client_id: None,
            google_client_secret: None,
            google_discovery_url: GOOGLE_DISCOVERY_URL.into(),
            cors_origins: vec![DEFAULT_CORS_ORIGIN.into()],
            frontend_url: DEFAULT_CORS_ORIGIN.into(),
            public_base_url: None,
            bind_addr: "127.0.0.1".into(),
            port: 0,
            rate_limit_enabled: false,
            trust_proxy: false,
            oauth_timeout: Duration::from_secs(5),
        }
    }

    pub fn google_configured(&self) -> bool {
        self.google_client_id.is_some() && self.google_client_secret.is_some()
    }

    pub fn using_default_secrets(&self) -> bool {
        self.secret_key == DEFAULT_SECRET_KEY || self.jwt_secret == DEFAULT_JWT_SECRET
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let trimmed = value.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })
}

fn parse_origins(value: String) -> Vec<String> {
    let mut origins: Vec<String> = value
        .split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(|origin| origin.trim_end_matches('/').to_string())
        .collect();
    origins.dedup();
    origins
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_are_trimmed_and_empty_values_dropped() {
        let origins = parse_origins(" http://a.test/ , ,http://b.test ".into());
        assert_eq!(origins, vec!["http://a.test", "http://b.test"]);
    }

    #[test]
    fn bool_parser_accepts_common_values() {
        assert_eq!(parse_bool("TRUE"), Some(true));
        assert_eq!(parse_bool("off"), Some(false));
        assert_eq!(parse_bool("maybe"), None);
    }
}
