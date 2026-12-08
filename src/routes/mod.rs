pub mod auth;
pub mod google;
pub mod system;
pub mod tasks;

use std::net::SocketAddr;

use axum::body::Bytes;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use crate::error::ApiError;
use crate::security::{decode_access_token, JwtError};
use crate::state::{client_ip, AppState};

/// Lee un cuerpo JSON que debe ser un objeto no vacío, como espera el Flask original.
pub fn parse_json_object(body: &Bytes) -> Result<Option<Value>, ApiError> {
    if body.is_empty() {
        return Ok(None);
    }

    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(map)) if !map.is_empty() => Ok(Some(Value::Object(map))),
        Ok(_) => Ok(None),
        Err(_) => Err(ApiError::bad_request("JSON inválido")),
    }
}

pub fn require_auth(headers: &HeaderMap, state: &AppState) -> Result<String, ApiError> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(ApiError::missing_token)?;

    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .ok_or_else(ApiError::invalid_token)?;

    match decode_access_token(token, &state.config.jwt_secret) {
        Ok(claims) => Ok(claims.sub),
        Err(JwtError::Expired) => Err(ApiError::expired_token()),
        Err(JwtError::Invalid) => Err(ApiError::invalid_token()),
    }
}

pub async fn check_route_limit(
    state: &AppState,
    headers: &HeaderMap,
    addr: SocketAddr,
    bucket: &str,
    limits: &[(u64, u32)],
) -> Result<(), ApiError> {
    let ip = client_ip(headers, addr, state.config.trust_proxy);
    if state.limiter.check_route(&ip, bucket, limits).await {
        Ok(())
    } else {
        Err(ApiError::too_many_requests())
    }
}

/// Werkzeug `<int:id>` solo acepta dígitos; cualquier otra cosa no casa con la ruta.
pub fn parse_task_id(raw: &str) -> Result<i64, ApiError> {
    if raw.is_empty() || !raw.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(ApiError::not_found("Ruta no encontrada"));
    }

    raw.parse::<i64>()
        .map_err(|_| ApiError::not_found("Ruta no encontrada"))
}

pub fn redirect(location: &str) -> Response {
    let mut response = StatusCode::FOUND.into_response();
    match HeaderValue::from_str(location) {
        Ok(value) => {
            response.headers_mut().insert(header::LOCATION, value);
        }
        Err(err) => {
            tracing::error!(error = %err, "no se pudo construir la cabecera Location");
        }
    }
    response
}

pub fn json_response(status: StatusCode, value: &Value) -> Response {
    crate::json::json_response(status, value)
}
