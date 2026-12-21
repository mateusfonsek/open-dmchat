//! The template catalogue (ADR-0010). System data: not scoped to an Account.

use serde_json::Value;
use sqlx::{PgExecutor, PgPool};

/// Upserts every shipped template version by `(id, version)`. Called at
/// startup.
pub async fn seed(pool: &PgPool, templates: &[(String, i32, Value)]) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for (id, version, definition) in templates {
        sqlx::query(
            "INSERT INTO template (id, version, definition) VALUES ($1, $2, $3)
             ON CONFLICT (id, version) DO UPDATE SET definition = excluded.definition",
        )
        .bind(id)
        .bind(version)
        .bind(definition)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// The definition of one template version.
pub async fn find<'e>(
    executor: impl PgExecutor<'e>,
    id: &str,
    version: i32,
) -> sqlx::Result<Option<Value>> {
    sqlx::query_scalar("SELECT definition FROM template WHERE id = $1 AND version = $2")
        .bind(id)
        .bind(version)
        .fetch_optional(executor)
        .await
}

/// The latest version of a template.
pub async fn latest<'e>(
    executor: impl PgExecutor<'e>,
    id: &str,
) -> sqlx::Result<Option<(i32, Value)>> {
    sqlx::query_as(
        "SELECT version, definition FROM template WHERE id = $1 ORDER BY version DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(executor)
    .await
}
