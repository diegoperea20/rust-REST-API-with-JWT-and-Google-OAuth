use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    body: Value,
    source: Option<anyhow::Error>,
}

impl ApiError {
    pub fn new(status: StatusCode, error: impl Into<String>) -> Self {
        Self {
            status,
            body: json!({ "error": error.into() }),
            source: None,
        }
    }

    pub fn with_message(
        status: StatusCode,
        error: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status,
            body: json!({ "error": error.into(), "message": message.into() }),
            source: None,
        }
    }

    pub fn bad_request(error: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, error)
    }

    pub fn unauthorized(error: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, error)
    }

    pub fn forbidden(error: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, error)
    }

    pub fn not_found(error: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, error)
    }

    pub fn conflict(error: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, error)
    }

    pub fn internal(context: impl Into<String>, source: impl Into<anyhow::Error>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            body: json!({ "error": context.into() }),
            source: Some(source.into()),
        }
    }

    pub fn missing_token() -> Self {
        Self::with_message(
            StatusCode::UNAUTHORIZED,
            "Token de autorización requerido",
            "Debes proporcionar un token de autenticación válido",
        )
    }

    pub fn invalid_token() -> Self {
        Self::with_message(
            StatusCode::UNAUTHORIZED,
            "Token inválido",
            "El token proporcionado no es válido",
        )
    }

    pub fn expired_token() -> Self {
        Self::with_message(
            StatusCode::UNAUTHORIZED,
            "El token ha expirado",
            "Por favor inicia sesión nuevamente",
        )
    }

    pub fn too_many_requests() -> Self {
        Self::with_message(
            StatusCode::TOO_MANY_REQUESTS,
            "Demasiadas peticiones",
            "Has excedido el límite de peticiones. Por favor intenta más tarde.",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let Some(source) = &self.source {
            tracing::error!(error = %source, "error interno en una petición");
        }
        crate::json::json_response(self.status, &self.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_token_has_flask_compatible_body() {
        let error = ApiError::missing_token();
        assert_eq!(error.status, StatusCode::UNAUTHORIZED);
        assert_eq!(error.body["error"], "Token de autorización requerido");
        assert_eq!(
            error.body["message"],
            "Debes proporcionar un token de autenticación válido"
        );
    }
}
