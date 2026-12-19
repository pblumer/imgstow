//! Edit presets (EDIT-01, ADR 0037).

use crate::convert::*;
use imgstow_application::preset::EditPreset;
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{EditPresetId, EditRecipe};
use sqlx::sqlite::SqliteRow;
use sqlx::{Sqlite, SqlitePool, Transaction};

fn from_row(row: &SqliteRow) -> AppResult<EditPreset> {
    let recipe: String = get(row, "recipe")?;
    Ok(EditPreset {
        id: get_id(row, "id")?,
        name: get(row, "name")?,
        recipe: serde_json::from_str(&recipe).map_err(|_| corrupt("recipe", "unreadable recipe"))?,
        revision: ucount("revision", get(row, "revision")?)?,
        created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
        updated_at: parse_ts("updated_at", &get::<String>(row, "updated_at")?)?,
    })
}

fn key(name: &str) -> String {
    name.to_lowercase()
}

fn name_taken(err: sqlx::Error) -> AppError {
    match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            AppError::Conflict("a preset with this name already exists".into())
        }
        _ => db_err(err),
    }
}

fn to_json(recipe: &EditRecipe) -> AppResult<String> {
    serde_json::to_string(recipe).map_err(|e| AppError::Internal(format!("recipe: {e}")))
}

async fn fetch(tx: &mut Transaction<'_, Sqlite>, id: EditPresetId) -> AppResult<EditPreset> {
    let row = sqlx::query("SELECT * FROM edit_presets WHERE id = ?1")
        .bind(id.to_string())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| AppError::NotFound(format!("edit preset {id}")))?;
    from_row(&row)
}

async fn current(tx: &mut Transaction<'_, Sqlite>, id: EditPresetId, revision: u64) -> AppResult<EditPreset> {
    let preset = fetch(tx, id).await?;
    if preset.revision != revision {
        return Err(AppError::Conflict(
            "the preset was changed elsewhere in the meantime; reload and try again".into(),
        ));
    }
    Ok(preset)
}

pub async fn list(pool: &SqlitePool) -> AppResult<Vec<EditPreset>> {
    let rows = sqlx::query("SELECT * FROM edit_presets ORDER BY name_key, id")
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    rows.iter().map(from_row).collect()
}

pub async fn get_one(pool: &SqlitePool, id: EditPresetId) -> AppResult<Option<EditPreset>> {
    let row = sqlx::query("SELECT * FROM edit_presets WHERE id = ?1")
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    row.as_ref().map(from_row).transpose()
}

pub async fn create(pool: &SqlitePool, name: &str, recipe: &EditRecipe, max_presets: usize) -> AppResult<EditPreset> {
    let now = now();
    let id = EditPresetId::new();
    let mut tx = write_tx(pool).await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM edit_presets")
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
    if usize::try_from(count).unwrap_or(usize::MAX) >= max_presets {
        return Err(AppError::Conflict(format!(
            "there can be at most {max_presets} presets"
        )));
    }
    sqlx::query(
        "INSERT INTO edit_presets (id, name, name_key, recipe, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
    )
    .bind(id.to_string())
    .bind(name)
    .bind(key(name))
    .bind(to_json(recipe)?)
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(name_taken)?;
    let preset = fetch(&mut tx, id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(preset)
}

pub async fn update(
    pool: &SqlitePool,
    id: EditPresetId,
    revision: u64,
    name: Option<&str>,
    recipe: Option<&EditRecipe>,
) -> AppResult<EditPreset> {
    let mut tx = write_tx(pool).await?;
    let old = current(&mut tx, id, revision).await?;
    let name = name.unwrap_or(&old.name);
    let recipe = recipe.unwrap_or(&old.recipe);
    sqlx::query(
        "UPDATE edit_presets SET name = ?2, name_key = ?3, recipe = ?4, revision = revision + 1, updated_at = ?5
         WHERE id = ?1",
    )
    .bind(id.to_string())
    .bind(name)
    .bind(key(name))
    .bind(to_json(recipe)?)
    .bind(now())
    .execute(&mut *tx)
    .await
    .map_err(name_taken)?;
    let preset = fetch(&mut tx, id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(preset)
}

pub async fn delete(pool: &SqlitePool, id: EditPresetId, revision: u64) -> AppResult<()> {
    let mut tx = write_tx(pool).await?;
    current(&mut tx, id, revision).await?;
    sqlx::query("DELETE FROM edit_presets WHERE id = ?1")
        .bind(id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(())
}
