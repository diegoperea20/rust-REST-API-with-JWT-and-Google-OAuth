use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;

/// Convierte una URL estilo SQLAlchemy en una ruta de SQLite.
pub fn sqlite_path(database_url: &str) -> Result<PathBuf> {
    let url = database_url.trim();
    if url.is_empty() {
        bail!("DATABASE_URL está vacía");
    }

    if let Some(rest) = url.strip_prefix("sqlite:///") {
        return Ok(PathBuf::from(rest));
    }
    if let Some(rest) = url.strip_prefix("sqlite://") {
        return Ok(PathBuf::from(rest));
    }
    if let Some(rest) = url.strip_prefix("sqlite:") {
        return Ok(PathBuf::from(rest));
    }
    if url.contains("://") {
        bail!("solo se soporta SQLite; DATABASE_URL={url}");
    }

    Ok(PathBuf::from(url))
}

pub async fn connect(database_url: &str) -> Result<SqlitePool> {
    let path = sqlite_path(database_url)?;
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await
        .with_context(|| format!("no se pudo abrir la base de datos {}", path.display()))
}

/// Crea el esquema que SQLAlchemy genera para los modelos `User` y `Task`.
pub async fn ensure_schema(pool: &SqlitePool) -> Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS user (
            id INTEGER NOT NULL PRIMARY KEY,
            username VARCHAR(150) NOT NULL UNIQUE,
            password_hash VARCHAR(150),
            created_at DATETIME,
            last_login DATETIME
        )
        "#,
    )
    .execute(pool)
    .await
    .context("no se pudo crear la tabla user")?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS task (
            id INTEGER NOT NULL PRIMARY KEY,
            user VARCHAR(200) NOT NULL,
            title VARCHAR(100) NOT NULL,
            description VARCHAR(200),
            created_at DATETIME
        )
        "#,
    )
    .execute(pool)
    .await
    .context("no se pudo crear la tabla task")?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sqlalchemy_sqlite_urls() {
        assert_eq!(
            sqlite_path("sqlite:///app.db").unwrap(),
            PathBuf::from("app.db")
        );
        assert_eq!(
            sqlite_path("sqlite://app.db").unwrap(),
            PathBuf::from("app.db")
        );
        assert_eq!(
            sqlite_path("sqlite:app.db").unwrap(),
            PathBuf::from("app.db")
        );
        assert_eq!(sqlite_path("app.db").unwrap(), PathBuf::from("app.db"));
    }

    #[test]
    fn rejects_non_sqlite_urls() {
        assert!(sqlite_path("postgresql://localhost/db").is_err());
    }
}
