use std::net::SocketAddr;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::config::Config;
use crate::error::ApiError;
use crate::models::UserRow;
use crate::routes::{check_route_limit, json_response, parse_json_object, redirect};
use crate::security::{create_access_token, random_urlsafe};
use crate::state::{read_session_cookie, session_set_cookie, AppState, SessionData};
use crate::time::{now_db, now_epoch};

/// Parámetros que Google envía al callback OAuth.
#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
}

enum OAuthOutcome {
    Success { access_token: String, user: Value },
    NoToken,
    NoEmail,
}

/// `GET /api/login/google`: guarda el state en la sesión y redirige a Google.
pub async fn login_google(State(state): State<AppState>, headers: HeaderMap) -> Response {
    match start_google_login(&state, &headers).await {
        Ok(response) => response,
        Err(err) => {
            tracing::error!(error = %err, "error al iniciar sesión con Google");
            ApiError::internal("Error al iniciar sesión con Google", err).into_response()
        }
    }
}

async fn start_google_login(state: &AppState, headers: &HeaderMap) -> anyhow::Result<Response> {
    let oauth_state = random_urlsafe(32);
    let redirect_uri = callback_url(&state.config, headers);

    let session_id = state
        .sessions
        .create(SessionData {
            oauth_state: Some(oauth_state.clone()),
            oauth_state_time: Some(now_epoch()),
            oauth_redirect_uri: Some(redirect_uri.clone()),
        })
        .await;

    let nonce = random_urlsafe(32);
    let authorization_url = state
        .oauth
        .authorization_url(&redirect_uri, &oauth_state, &nonce)
        .await?;

    let mut response = redirect(&authorization_url);
    response
        .headers_mut()
        .append(header::SET_COOKIE, session_set_cookie(&session_id));

    tracing::info!("iniciando OAuth con Google");
    Ok(response)
}

/// `GET /authorize/google`: valida el state, obtiene el usuario y crea el código temporal.
pub async fn authorize_google(
    State(state): State<AppState>,
    Query(params): Query<CallbackQuery>,
    headers: HeaderMap,
) -> Response {
    let frontend_url = state.config.frontend_url.trim_end_matches('/').to_string();
    let session_id = read_session_cookie(&headers);
    let session = match session_id.as_deref() {
        Some(id) => state.sessions.get(id).await,
        None => None,
    };

    if !validate_oauth_state(&session, params.state.as_deref()) {
        tracing::warn!("validación del state OAuth falló");
        if let Some(id) = session_id.as_deref() {
            state.sessions.remove(id).await;
        }
        return redirect(&format!(
            "{frontend_url}/auth/google/callback?error=invalid_state"
        ));
    }

    // El state es de un solo uso.
    if let Some(id) = session_id.as_deref() {
        state.sessions.remove(id).await;
    }

    let redirect_uri = session
        .as_ref()
        .and_then(|data| data.oauth_redirect_uri.clone())
        .unwrap_or_else(|| callback_url(&state.config, &headers));

    if params.error.is_some() {
        tracing::warn!("Google devolvió un error en el callback OAuth");
        return redirect(&format!(
            "{frontend_url}/auth/google/callback?error=auth_failed"
        ));
    }

    let Some(code) = params
        .code
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        tracing::error!("no se recibió código de Google");
        return redirect(&format!(
            "{frontend_url}/auth/google/callback?error=auth_failed"
        ));
    };

    match complete_google_callback(&state, code, &redirect_uri).await {
        Ok(OAuthOutcome::Success { access_token, user }) => {
            let auth_code = random_urlsafe(24);
            state
                .auth_codes
                .store(auth_code.clone(), access_token, user)
                .await;

            tracing::info!("código de autorización generado");
            redirect(&format!(
                "{frontend_url}/auth/google/callback?code={auth_code}"
            ))
        }
        Ok(OAuthOutcome::NoToken) => {
            tracing::error!("no se recibió token de Google");
            redirect(&format!(
                "{frontend_url}/auth/google/callback?error=no_token"
            ))
        }
        Ok(OAuthOutcome::NoEmail) => {
            tracing::warn!("no se recibió email de Google");
            redirect(&format!(
                "{frontend_url}/auth/google/callback?error=no_email"
            ))
        }
        Err(err) => {
            tracing::error!(error = %err, "error en la autorización de Google");
            redirect(&format!(
                "{frontend_url}/auth/google/callback?error=auth_failed"
            ))
        }
    }
}

/// `POST /api/auth/google/exchange`: cambia el código temporal por el JWT.
pub async fn exchange_google_code(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    check_route_limit(&state, &headers, addr, "google-exchange", &[(60, 10)]).await?;

    let Some(data) = parse_json_object(&body)? else {
        return Err(ApiError::bad_request("Código requerido"));
    };

    let Some(code) = data.get("code") else {
        return Err(ApiError::bad_request("Código requerido"));
    };

    let code = code.as_str().unwrap_or_default().trim();
    if code.is_empty() {
        return Err(ApiError::bad_request("Código vacío"));
    }

    let Some(entry) = state.auth_codes.retrieve(code).await else {
        tracing::warn!("intento de uso de código OAuth inválido o expirado");
        return Err(ApiError::unauthorized("Código inválido o expirado"));
    };

    tracing::info!("código OAuth intercambiado exitosamente");

    Ok(json_response(
        StatusCode::OK,
        &json!({
            "message": "Autenticación con Google exitosa",
            "access_token": entry.token,
            "user": entry.user,
        }),
    ))
}

fn validate_oauth_state(session: &Option<SessionData>, provided: Option<&str>) -> bool {
    let Some(session) = session else {
        return false;
    };
    let Some(expected) = session.oauth_state.as_deref() else {
        return false;
    };
    let Some(provided) = provided.map(str::trim).filter(|value| !value.is_empty()) else {
        return false;
    };
    if provided != expected {
        return false;
    }
    let Some(state_time) = session.oauth_state_time else {
        return false;
    };

    now_epoch() - state_time <= 600
}

async fn complete_google_callback(
    state: &AppState,
    code: &str,
    redirect_uri: &str,
) -> anyhow::Result<OAuthOutcome> {
    let Some(access_token) = state.oauth.exchange_code(code, redirect_uri).await? else {
        return Ok(OAuthOutcome::NoToken);
    };

    let user_info = state.oauth.userinfo(&access_token).await?;
    let email = user_info
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());

    let Some(email) = email else {
        return Ok(OAuthOutcome::NoEmail);
    };

    let user = find_or_create_oauth_user(state, email).await?;
    let access_token = create_access_token(
        email,
        &state.config.jwt_secret,
        state.config.jwt_expires_secs,
    )
    .map_err(|_| anyhow::anyhow!("no se pudo crear el token JWT"))?;

    Ok(OAuthOutcome::Success {
        access_token,
        user: user.to_json(),
    })
}

async fn find_or_create_oauth_user(state: &AppState, email: &str) -> anyhow::Result<UserRow> {
    let existing = sqlx::query_as::<_, UserRow>(
        "SELECT id, username, password_hash, created_at, last_login \
         FROM user WHERE username = ?",
    )
    .bind(email)
    .fetch_optional(&state.pool)
    .await?;

    if let Some(mut user) = existing {
        let last_login = now_db();
        sqlx::query("UPDATE user SET last_login = ? WHERE id = ?")
            .bind(&last_login)
            .bind(user.id)
            .execute(&state.pool)
            .await?;
        user.last_login = Some(last_login);
        return Ok(user);
    }

    let created_at = now_db();
    let result = sqlx::query(
        "INSERT INTO user (username, password_hash, created_at, last_login) \
         VALUES (?, NULL, ?, ?)",
    )
    .bind(email)
    .bind(&created_at)
    .bind(&created_at)
    .execute(&state.pool)
    .await?;

    tracing::info!(username = %email, "nuevo usuario OAuth creado");

    Ok(UserRow {
        id: result.last_insert_rowid(),
        username: email.to_string(),
        password_hash: None,
        created_at: Some(created_at.clone()),
        last_login: Some(created_at),
    })
}

/// URL de callback: `PUBLIC_BASE_URL` si está configurada; si no, la del request.
pub fn callback_url(config: &Config, headers: &HeaderMap) -> String {
    if let Some(base) = config.public_base_url.as_deref() {
        return format!("{base}/authorize/google");
    }

    let scheme = if config.trust_proxy {
        headers
            .get("x-forwarded-proto")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(',').next())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("http")
    } else {
        "http"
    };

    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("localhost:5000");

    format!("{scheme}://{host}/authorize/google")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_or_expired_state() {
        assert!(!validate_oauth_state(&None, Some("abc")));

        let session = SessionData {
            oauth_state: Some("abc".into()),
            oauth_state_time: Some(now_epoch()),
            oauth_redirect_uri: None,
        };
        assert!(validate_oauth_state(&Some(session.clone()), Some("abc")));
        assert!(!validate_oauth_state(&Some(session.clone()), Some("other")));
        assert!(!validate_oauth_state(&Some(session.clone()), None));

        let expired = SessionData {
            oauth_state_time: Some(now_epoch() - 601),
            ..session
        };
        assert!(!validate_oauth_state(&Some(expired), Some("abc")));
    }
}
