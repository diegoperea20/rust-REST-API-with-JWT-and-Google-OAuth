use std::collections::HashMap;
use std::net::SocketAddr;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{json, Value};
use sqlx::{QueryBuilder, Sqlite};

use crate::error::ApiError;
use crate::models::TaskRow;
use crate::routes::{
    check_route_limit, json_response, parse_json_object, parse_task_id, require_auth,
};
use crate::state::AppState;
use crate::time::now_db;

pub async fn create_task(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let current_username = require_auth(&headers, &state)?;
    check_route_limit(&state, &headers, addr, "task-write", &[(60, 20)]).await?;

    let Some(data) = parse_json_object(&body)? else {
        return Err(ApiError::bad_request("No se proporcionaron datos"));
    };

    let user = data
        .get("user")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let title = data
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let description = data
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();

    if user.is_empty() || title.is_empty() {
        return Err(ApiError::bad_request("User y title son requeridos"));
    }

    if user != current_username {
        return Err(ApiError::forbidden(
            "No autorizado para crear tareas de otro usuario",
        ));
    }

    let created_at = now_db();
    let result =
        sqlx::query("INSERT INTO task (user, title, description, created_at) VALUES (?, ?, ?, ?)")
            .bind(&user)
            .bind(&title)
            .bind(&description)
            .bind(&created_at)
            .execute(&state.pool)
            .await
            .map_err(|err| ApiError::internal("Error al crear tarea", err))?;

    let task = TaskRow {
        id: result.last_insert_rowid(),
        user,
        title,
        description: Some(description),
        created_at: Some(created_at),
    };

    tracing::info!(task_id = task.id, title = %task.title, "tarea creada");

    Ok(json_response(StatusCode::CREATED, &task.to_json()))
}

pub async fn get_tasks(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_auth(&headers, &state)?;

    let tasks = sqlx::query_as::<_, TaskRow>(
        "SELECT id, user, title, description, created_at FROM task ORDER BY id",
    )
    .fetch_all(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al obtener tareas", err))?;

    Ok(json_response(StatusCode::OK, &tasks_json(&tasks)))
}

pub async fn get_tasks_by_user(
    State(state): State<AppState>,
    Path(user): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let current_username = require_auth(&headers, &state)?;

    if user != current_username {
        return Err(ApiError::forbidden(
            "No autorizado para ver tareas de otro usuario",
        ));
    }

    let tasks = sqlx::query_as::<_, TaskRow>(
        "SELECT id, user, title, description, created_at FROM task \
         WHERE user = ? ORDER BY id",
    )
    .bind(&user)
    .fetch_all(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al obtener tareas del usuario", err))?;

    Ok(json_response(StatusCode::OK, &tasks_json(&tasks)))
}

pub async fn get_task_by_id(
    State(state): State<AppState>,
    Path(id_raw): Path<String>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let id = parse_task_id(&id_raw)?;
    let current_username = require_auth(&headers, &state)?;
    let user = params
        .get("user")
        .map(String::as_str)
        .unwrap_or(current_username.as_str());

    let task = sqlx::query_as::<_, TaskRow>(
        "SELECT id, user, title, description, created_at FROM task \
         WHERE id = ? AND user = ?",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al obtener tarea", err))?;

    let Some(task) = task else {
        return Err(ApiError::not_found("Tarea no encontrada"));
    };

    if task.user != current_username {
        return Err(ApiError::forbidden("No autorizado para ver esta tarea"));
    }

    Ok(json_response(StatusCode::OK, &task.to_json()))
}

pub async fn update_task(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id_raw): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let id = parse_task_id(&id_raw)?;
    let current_username = require_auth(&headers, &state)?;
    check_route_limit(&state, &headers, addr, "task-write", &[(60, 20)]).await?;

    let Some(data) = parse_json_object(&body)? else {
        return Err(ApiError::bad_request("No se proporcionaron datos"));
    };

    let task = sqlx::query_as::<_, TaskRow>(
        "SELECT id, user, title, description, created_at FROM task WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al actualizar tarea", err))?;

    let Some(task) = task else {
        return Err(ApiError::not_found("Tarea no encontrada"));
    };

    if task.user != current_username {
        return Err(ApiError::forbidden(
            "No autorizado para actualizar esta tarea",
        ));
    }

    let mut user = task.user.clone();
    let mut title = task.title.clone();
    let mut description = task.description.clone();

    if let Some(value) = data.get("user").and_then(Value::as_str) {
        let value = value.trim();
        if !value.is_empty() {
            user = value.to_string();
        }
    }

    if let Some(value) = data.get("title").and_then(Value::as_str) {
        let value = value.trim();
        if !value.is_empty() {
            title = value.to_string();
        }
    }

    if let Some(value) = data.get("description") {
        description = if value.is_null() {
            None
        } else {
            value.as_str().map(|text| text.trim().to_string())
        };
    }

    sqlx::query("UPDATE task SET user = ?, title = ?, description = ? WHERE id = ?")
        .bind(&user)
        .bind(&title)
        .bind(&description)
        .bind(id)
        .execute(&state.pool)
        .await
        .map_err(|err| ApiError::internal("Error al actualizar tarea", err))?;

    let updated = TaskRow {
        id: task.id,
        user,
        title,
        description,
        created_at: task.created_at,
    };

    tracing::info!(task_id = updated.id, "tarea actualizada");

    Ok(json_response(StatusCode::OK, &updated.to_json()))
}

pub async fn delete_task(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id_raw): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let id = parse_task_id(&id_raw)?;
    let current_username = require_auth(&headers, &state)?;
    check_route_limit(&state, &headers, addr, "task-write", &[(60, 20)]).await?;

    let task = sqlx::query_as::<_, TaskRow>(
        "SELECT id, user, title, description, created_at FROM task WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al eliminar tarea", err))?;

    let Some(task) = task else {
        return Err(ApiError::not_found("Tarea no encontrada"));
    };

    if task.user != current_username {
        return Err(ApiError::forbidden(
            "No autorizado para eliminar esta tarea",
        ));
    }

    sqlx::query("DELETE FROM task WHERE id = ?")
        .bind(id)
        .execute(&state.pool)
        .await
        .map_err(|err| ApiError::internal("Error al eliminar tarea", err))?;

    tracing::info!(task_id = task.id, "tarea eliminada");

    Ok(json_response(StatusCode::OK, &task.to_json()))
}

pub async fn delete_all_tasks_by_user(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(user): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let current_username = require_auth(&headers, &state)?;
    check_route_limit(&state, &headers, addr, "task-deleteall", &[(60, 5)]).await?;

    if user != current_username {
        return Err(ApiError::forbidden(
            "No autorizado para eliminar tareas de otro usuario",
        ));
    }

    let tasks = sqlx::query_as::<_, TaskRow>(
        "SELECT id, user, title, description, created_at FROM task \
         WHERE user = ? ORDER BY id",
    )
    .bind(&user)
    .fetch_all(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al eliminar todas las tareas", err))?;

    if tasks.is_empty() {
        return Ok(json_response(
            StatusCode::OK,
            &json!({ "message": "No hay tareas para eliminar", "tasks": [] }),
        ));
    }

    sqlx::query("DELETE FROM task WHERE user = ?")
        .bind(&user)
        .execute(&state.pool)
        .await
        .map_err(|err| ApiError::internal("Error al eliminar todas las tareas", err))?;

    tracing::info!(user = %user, "todas las tareas eliminadas");

    Ok(json_response(StatusCode::OK, &tasks_json(&tasks)))
}

pub async fn get_same_count(
    State(state): State<AppState>,
    Path(user): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let current_username = require_auth(&headers, &state)?;

    if user != current_username {
        return Err(ApiError::forbidden("No autorizado"));
    }

    let titles = sqlx::query_scalar::<_, String>(
        "SELECT DISTINCT title FROM task WHERE user = ? ORDER BY title",
    )
    .bind(&user)
    .fetch_all(&state.pool)
    .await
    .map_err(|err| ApiError::internal("Error al obtener conteo de títulos", err))?;

    if titles.is_empty() {
        return Ok(json_response(
            StatusCode::OK,
            &json!({ "message": "No tienes tareas creadas.", "results": [] }),
        ));
    }

    let mut builder = QueryBuilder::<Sqlite>::new(
        "SELECT COUNT(DISTINCT user), title FROM task WHERE title IN (",
    );
    {
        let mut separated = builder.separated(", ");
        for title in &titles {
            separated.push_bind(title.as_str());
        }
    }
    builder
        .push(") AND user <> ")
        .push_bind(user.as_str())
        .push(" GROUP BY title ORDER BY title");

    let rows = builder
        .build_query_as::<(i64, String)>()
        .fetch_all(&state.pool)
        .await
        .map_err(|err| ApiError::internal("Error al obtener conteo de títulos", err))?;

    if rows.is_empty() {
        return Ok(json_response(
            StatusCode::OK,
            &json!({ "message": "Ningún título coincide con otros usuarios.", "results": [] }),
        ));
    }

    let results: Vec<Value> = rows
        .iter()
        .map(|(count, title)| {
            json!({
                "Number of titles": count,
                "title": title,
            })
        })
        .collect();

    Ok(json_response(
        StatusCode::OK,
        &json!({ "results": results }),
    ))
}

pub async fn get_same_title_email(
    State(state): State<AppState>,
    Path(user): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let current_username = require_auth(&headers, &state)?;

    if user != current_username {
        return Err(ApiError::forbidden("No autorizado"));
    }

    let titles = sqlx::query_scalar::<_, String>("SELECT title FROM task WHERE user = ?")
        .bind(&user)
        .fetch_all(&state.pool)
        .await
        .map_err(|err| ApiError::internal("Error al obtener emails de títulos", err))?;

    if titles.is_empty() {
        return Ok(json_response(
            StatusCode::OK,
            &json!({ "message": "Ningún título coincide con otros usuarios.", "results": [] }),
        ));
    }

    let mut builder = QueryBuilder::<Sqlite>::new("SELECT title, user FROM task WHERE title IN (");
    {
        let mut separated = builder.separated(", ");
        for title in &titles {
            separated.push_bind(title.as_str());
        }
    }
    builder
        .push(") AND user <> ")
        .push_bind(user.as_str())
        .push(" ORDER BY id");

    let rows = builder
        .build_query_as::<(String, String)>()
        .fetch_all(&state.pool)
        .await
        .map_err(|err| ApiError::internal("Error al obtener emails de títulos", err))?;

    if rows.is_empty() {
        return Ok(json_response(
            StatusCode::OK,
            &json!({ "message": "Ningún título coincide con otros usuarios.", "results": [] }),
        ));
    }

    let mut order: Vec<String> = Vec::new();
    let mut grouped: HashMap<String, Vec<String>> = HashMap::new();

    for (title, email) in rows {
        let emails = grouped.entry(title.clone()).or_insert_with(|| {
            order.push(title);
            Vec::new()
        });

        if !emails.iter().any(|existing| existing == &email) {
            emails.push(email);
        }
    }

    let results: Vec<Value> = order
        .iter()
        .filter_map(|title| {
            grouped.get(title).map(|emails| {
                json!({
                    "title": title,
                    "emails": emails,
                })
            })
        })
        .collect();

    Ok(json_response(
        StatusCode::OK,
        &json!({ "results": results }),
    ))
}

fn tasks_json(tasks: &[TaskRow]) -> Value {
    Value::Array(tasks.iter().map(TaskRow::to_json).collect())
}
