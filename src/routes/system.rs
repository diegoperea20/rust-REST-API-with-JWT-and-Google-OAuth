use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::json;

use crate::error::ApiError;
use crate::routes::{json_response, require_auth};
use crate::state::AppState;
use crate::time::utc_now_iso;

pub async fn health(State(state): State<AppState>) -> Response {
    let database = match sqlx::query("SELECT 1").fetch_one(&state.pool).await {
        Ok(_) => "connected",
        Err(err) => {
            tracing::error!(error = %err, "health check de base de datos falló");
            "disconnected"
        }
    };

    json_response(
        StatusCode::OK,
        &json!({
            "status": "ok",
            "message": "API Flask funcionando correctamente",
            "database": database,
            "timestamp": utc_now_iso(),
        }),
    )
}

pub async fn stats(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_auth(&headers, &state)?;

    let total_users = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM user")
        .fetch_one(&state.pool)
        .await
        .map_err(|err| ApiError::internal("Error al obtener estadísticas", err))?;

    let active_codes = state.auth_codes.active_count().await;

    Ok(json_response(
        StatusCode::OK,
        &json!({
            "total_users": total_users,
            "active_auth_codes": active_codes,
            "timestamp": utc_now_iso(),
        }),
    ))
}

pub async fn not_found() -> ApiError {
    ApiError::not_found("Ruta no encontrada")
}

pub async fn method_not_allowed() -> ApiError {
    ApiError::new(StatusCode::METHOD_NOT_ALLOWED, "Método no permitido")
}
