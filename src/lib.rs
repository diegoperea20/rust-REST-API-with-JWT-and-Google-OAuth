pub mod config;
pub mod db;
pub mod error;
pub mod json;
pub mod models;
pub mod oauth;
pub mod routes;
pub mod security;
pub mod state;
pub mod time;

use std::any::Any;
use std::net::SocketAddr;

use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{extract::State, Router};
use serde_json::json;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::cors::{AllowHeaders, AllowOrigin, CorsLayer};
use tower_http::trace::TraceLayer;

use crate::config::Config;
use crate::error::ApiError;
use crate::state::AppState;

/// Construye el router completo de la API.
pub fn build_router(state: AppState) -> Router {
    let cors = build_cors(&state.config);
    let limiter_state = state.clone();

    let router = Router::new()
        .route("/api/register", post(routes::auth::register))
        .route("/api/login", post(routes::auth::login))
        .route("/api/protected", get(routes::auth::protected))
        .route("/api/user/profile", get(routes::auth::profile))
        .route("/api/login/google", get(routes::google::login_google))
        .route("/authorize/google", get(routes::google::authorize_google))
        .route(
            "/api/auth/google/exchange",
            post(routes::google::exchange_google_code),
        )
        .route(
            "/api/tasks",
            post(routes::tasks::create_task).get(routes::tasks::get_tasks),
        )
        .route(
            "/api/tasks/user/{user}",
            get(routes::tasks::get_tasks_by_user),
        )
        .route(
            "/api/tasks/user/{user}/deleteall",
            delete(routes::tasks::delete_all_tasks_by_user),
        )
        .route(
            "/api/tasks/countsames/{user}",
            get(routes::tasks::get_same_count),
        )
        .route(
            "/api/tasks/countsame/{user}",
            get(routes::tasks::get_same_title_email),
        )
        .route(
            "/api/tasks/{id}",
            get(routes::tasks::get_task_by_id)
                .put(routes::tasks::update_task)
                .delete(routes::tasks::delete_task),
        )
        .route("/api/health", get(routes::system::health))
        .route("/api/stats", get(routes::system::stats))
        .fallback(routes::system::not_found)
        .method_not_allowed_fallback(routes::system::method_not_allowed)
        .with_state(state);

    router
        .route_layer(middleware::from_fn_with_state(
            limiter_state,
            global_rate_limit,
        ))
        .layer(CatchPanicLayer::custom(handle_panic))
        .layer(TraceLayer::new_for_http())
        .layer(cors)
}

/// Límites globales de Flask-Limiter: 200/día y 50/hora por IP.
async fn global_rate_limit(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if !state.config.rate_limit_enabled {
        return next.run(request).await;
    }

    let ip = request
        .extensions()
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().to_string())
        .unwrap_or_else(|| "unknown".to_string());

    let Some(endpoint) = request.extensions().get::<MatchedPath>() else {
        // Sin endpoint (404) Flask tampoco aplica los límites por defecto.
        return next.run(request).await;
    };
    let endpoint = endpoint.as_str().to_string();

    if !state.limiter.check_global(&ip, &endpoint).await {
        return ApiError::too_many_requests().into_response();
    }

    next.run(request).await
}

fn build_cors(config: &Config) -> CorsLayer {
    let origins: Vec<HeaderValue> = config
        .cors_origins
        .iter()
        .filter_map(|origin| HeaderValue::from_str(origin).ok())
        .collect();

    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_credentials(true)
        .allow_methods([
            Method::DELETE,
            Method::GET,
            Method::HEAD,
            Method::OPTIONS,
            Method::PATCH,
            Method::POST,
            Method::PUT,
        ])
        .allow_headers(AllowHeaders::mirror_request())
}

fn handle_panic(payload: Box<dyn Any + Send + 'static>) -> Response {
    let detail = if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else {
        "panic desconocido".to_string()
    };

    tracing::error!(panic = %detail, "panic al procesar una petición");
    crate::json::json_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        &json!({ "error": "Error interno del servidor" }),
    )
}

/// Estado compartido listo para el servidor y las pruebas.
pub fn build_state(config: Config, pool: sqlx::SqlitePool) -> AppState {
    AppState::new(config, pool)
}
