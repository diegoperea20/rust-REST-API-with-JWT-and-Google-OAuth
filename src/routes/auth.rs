use std::net::SocketAddr;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{json, Value};

use crate::error::ApiError;
use crate::models::UserRow;
use crate::routes::{check_route_limit, json_response, parse_json_object, require_auth};
use crate::security::{create_access_token, hash_password, verify_password};
use crate::state::AppState;
use crate::time::now_db;

pub async fn register(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    check_route_limit(&state, &headers, addr, "register", &[(60, 5)]).await?;

    let Some(data) = parse_json_object(&body)? else {
        return Err(ApiError::bad_request("No se proporcionaron datos"));
    };

    let username = string_field(&data, "username")
        .unwrap_or_default()
        .trim()
        .to_string();
    let password = string_field(&data, "password").unwrap_or_default();

    if username.is_empty() || password.is_empty() {
        return Err(ApiError::bad_request("Username y password son requeridos"));
    }

    if username.chars().count() < 3 {
        return Err(ApiError::bad_request(
            "El username debe tener al menos 3 caracteres",
        ));
    }

    if password.chars().count() < 6 {
        return Err(ApiError::bad_request(
            "La contraseña debe tener al menos 6 caracteres",
        ));
    }

    let existing = sqlx::query_as::<_, UserRow>(
        "SELECT id, username, password_hash, created_at, last_login \
         FROM user WHERE username = ?",
    )
    .bind(&username)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al registrar usuario", err))?;

    if existing.is_some() {
        return Err(ApiError::conflict("El username ya existe"));
    }

    let password_for_hash = password.clone();
    let password_hash = tokio::task::spawn_blocking(move || hash_password(&password_for_hash))
        .await
        .map_err(|err| ApiError::internal("Error al registrar usuario", err))?
        .map_err(|err| ApiError::internal("Error al registrar usuario", err))?;

    let created_at = now_db();
    let insert = sqlx::query(
        "INSERT INTO user (username, password_hash, created_at, last_login) \
         VALUES (?, ?, ?, ?)",
    )
    .bind(&username)
    .bind(&password_hash)
    .bind(&created_at)
    .bind(&created_at)
    .execute(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al registrar usuario", err))?;

    let id = insert.last_insert_rowid();
    let token = create_access_token(
        &username,
        &state.config.jwt_secret,
        state.config.jwt_expires_secs,
    )
    .map_err(|err| ApiError::internal("Error al registrar usuario", err))?;

    let user = UserRow {
        id,
        username,
        password_hash: None,
        created_at: Some(created_at.clone()),
        last_login: Some(created_at),
    };

    tracing::info!(username = %user.username, "usuario registrado exitosamente");

    Ok(json_response(
        StatusCode::CREATED,
        &json!({
            "message": "Usuario registrado exitosamente",
            "access_token": token,
            "user": user.to_json(),
        }),
    ))
}

pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    check_route_limit(&state, &headers, addr, "login", &[(60, 10)]).await?;

    let Some(data) = parse_json_object(&body)? else {
        return Err(ApiError::bad_request("No se proporcionaron datos"));
    };

    let username = string_field(&data, "username")
        .unwrap_or_default()
        .trim()
        .to_string();
    let password = string_field(&data, "password").unwrap_or_default();

    if username.is_empty() || password.is_empty() {
        return Err(ApiError::bad_request("Username y password son requeridos"));
    }

    let user = sqlx::query_as::<_, UserRow>(
        "SELECT id, username, password_hash, created_at, last_login \
         FROM user WHERE username = ?",
    )
    .bind(&username)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al iniciar sesión", err))?;

    let Some(user) = user else {
        tracing::warn!(username = %username, "intento de login fallido");
        return Err(ApiError::unauthorized("Username o password inválidos"));
    };

    let Some(stored_hash) = user.password_hash.clone() else {
        tracing::warn!(username = %username, "login sin contraseña (usuario OAuth)");
        return Err(ApiError::unauthorized("Username o password inválidos"));
    };

    let password_for_verify = password.clone();
    let authenticated =
        tokio::task::spawn_blocking(move || verify_password(&stored_hash, &password_for_verify))
            .await
            .map_err(|err| ApiError::internal("Error al iniciar sesión", err))?;

    if !authenticated {
        tracing::warn!(username = %username, "intento de login fallido");
        return Err(ApiError::unauthorized("Username o password inválidos"));
    }

    let last_login = now_db();
    sqlx::query("UPDATE user SET last_login = ? WHERE id = ?")
        .bind(&last_login)
        .bind(user.id)
        .execute(&state.pool)
        .await
        .map_err(|err| ApiError::internal("Error al iniciar sesión", err))?;

    let token = create_access_token(
        &username,
        &state.config.jwt_secret,
        state.config.jwt_expires_secs,
    )
    .map_err(|err| ApiError::internal("Error al iniciar sesión", err))?;

    tracing::info!(username = %username, "login exitoso");

    Ok(json_response(
        StatusCode::OK,
        &json!({
            "message": "Login exitoso",
            "access_token": token,
            "user": user.to_json(),
        }),
    ))
}

pub async fn protected(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let username = require_auth(&headers, &state)?;

    let user = sqlx::query_as::<_, UserRow>(
        "SELECT id, username, password_hash, created_at, last_login \
         FROM user WHERE username = ?",
    )
    .bind(&username)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al acceder a la ruta protegida", err))?;

    let Some(user) = user else {
        return Err(ApiError::not_found("Usuario no encontrado"));
    };

    Ok(json_response(
        StatusCode::OK,
        &json!({
            "message": "Acceso autorizado",
            "user": user.to_json(),
        }),
    ))
}

pub async fn profile(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let username = require_auth(&headers, &state)?;

    let user = sqlx::query_as::<_, UserRow>(
        "SELECT id, username, password_hash, created_at, last_login \
         FROM user WHERE username = ?",
    )
    .bind(&username)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al obtener perfil", err))?;

    let Some(user) = user else {
        return Err(ApiError::not_found("Usuario no encontrado"));
    };

    Ok(json_response(
        StatusCode::OK,
        &json!({ "user": user.to_json() }),
    ))
}

fn string_field(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}
