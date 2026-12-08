use std::net::SocketAddr;

use anyhow::{Context, Result};
use rust_rest_google_oauth::build_router;
use rust_rest_google_oauth::config::Config;
use rust_rest_google_oauth::db;
use rust_rest_google_oauth::state::AppState;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing();

    let config = Config::from_env().context("configuración inválida")?;
    let pool = db::connect(&config.database_url).await?;
    db::ensure_schema(&pool).await?;

    let state = AppState::new(config, pool);
    let router = build_router(state.clone());

    let bind_addr: SocketAddr = format!("{}:{}", state.config.bind_addr, state.config.port)
        .parse()
        .with_context(|| {
            format!(
                "BIND_ADDR/PORT inválidos: {}:{}",
                state.config.bind_addr, state.config.port
            )
        })?;

    let listener = TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("no se pudo escuchar en {bind_addr}"))?;
    let local_addr = listener.local_addr()?;

    if state.config.using_default_secrets() {
        tracing::warn!("usando SECRET_KEY/JWT_SECRET_KEY de desarrollo. Cámbialas en producción.");
    }
    if !state.config.google_configured() {
        tracing::warn!(
            "GOOGLE_CLIENT_ID/GOOGLE_CLIENT_SECRET no configurados: OAuth no funcionará."
        );
    }

    println!();
    println!("{}", "=".repeat(60));
    println!("Rust REST API - puerto equivalente a la API Flask");
    println!("{}", "=".repeat(60));
    println!("Servidor escuchando en http://{local_addr}");
    println!("CORS configurado para: {:?}", state.config.cors_origins);
    println!("Base de datos: {}", state.config.database_url);
    println!(
        "Rate limiting: {}",
        if state.config.rate_limit_enabled {
            "activo"
        } else {
            "desactivado"
        }
    );
    println!("{}", "=".repeat(60));
    println!();

    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("el servidor terminó con error")?;

    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();
}

async fn shutdown_signal() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        tracing::warn!(error = %err, "no se pudo escuchar Ctrl+C");
    }
}
