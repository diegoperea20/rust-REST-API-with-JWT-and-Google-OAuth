use serde_json::{json, Value};
use sqlx::FromRow;

use crate::time::python_isoformat;

#[derive(Debug, Clone, FromRow)]
pub struct UserRow {
    pub id: i64,
    pub username: String,
    pub password_hash: Option<String>,
    pub created_at: Option<String>,
    pub last_login: Option<String>,
}

impl UserRow {
    /// Mismo contrato que `User.to_dict()` en Flask.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "username": self.username,
            "created_at": python_isoformat(self.created_at.as_deref()),
        })
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct TaskRow {
    pub id: i64,
    pub user: String,
    pub title: String,
    pub description: Option<String>,
    pub created_at: Option<String>,
}

impl TaskRow {
    /// Mismo contrato que `TaskSchema` en Flask.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "user": self.user,
            "title": self.title,
            "description": self.description,
            "created_at": python_isoformat(self.created_at.as_deref()),
        })
    }
}
