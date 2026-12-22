//! Edit variants and their revision history (EDIT-01, CAT-06, ADR 0034).

use super::convert::*;
use super::{Db, DbRow, Pool};
use imgstow_application::edit::{EditRevision, EditStep, EditVariant};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{AssetId, EditRecipe, EditVariantId};
use sqlx::Transaction;

const SELECT: &str = "SELECT v.*, r.recipe AS head_recipe,
        (SELECT MIN(o.number) FROM edit_revisions o WHERE o.variant_id = v.id) AS oldest
      FROM edit_variants v
      LEFT JOIN edit_revisions r ON r.variant_id = v.id AND r.number = v.head";

fn from_row(row: &DbRow) -> AppResult<EditVariant> {
    let recipe: Option<String> = get(row, "head_recipe")?;
    let recipe = match recipe {
        Some(json) => serde_json::from_str(&json).map_err(|_| corrupt("recipe", "unreadable recipe"))?,
        None => EditRecipe::default(),
    };
    let number = |column: &str| -> AppResult<u32> {
        u32::try_from(get::<i64>(row, column)?).map_err(|_| corrupt(column, "out of range"))
    };
    let oldest: Option<i64> = get(row, "oldest")?;
    Ok(EditVariant {
        id: get_id(row, "id")?,
        asset_id: get_id(row, "asset_id")?,
        name: get(row, "name")?,
        recipe,
        head: number("head")?,
        latest: number("latest")?,
        oldest: oldest.and_then(|o| u32::try_from(o).ok()).unwrap_or(1),
        edited: get::<bool>(row, "edited")?,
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
            AppError::Conflict("this medium already has a variant with this name".into())
        }
        _ => db_err(err),
    }
}

fn to_json(recipe: &EditRecipe) -> AppResult<String> {
    serde_json::to_string(recipe).map_err(|e| AppError::Internal(format!("recipe: {e}")))
}

async fn fetch(tx: &mut Transaction<'_, Db>, id: EditVariantId) -> AppResult<EditVariant> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!("{SELECT} WHERE v.id = $1")))
        .bind(id.to_string())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| AppError::NotFound(format!("edit variant {id}")))?;
    from_row(&row)
}

/// Loads a variant and checks the concurrency token.
async fn current(tx: &mut Transaction<'_, Db>, id: EditVariantId, revision: u64) -> AppResult<EditVariant> {
    let variant = fetch(tx, id).await?;
    if variant.revision != revision {
        return Err(AppError::Conflict(
            "the edit was changed elsewhere in the meantime; reload and try again".into(),
        ));
    }
    Ok(variant)
}

pub async fn list(pool: &Pool, asset: AssetId) -> AppResult<Vec<EditVariant>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE v.asset_id = $1 ORDER BY v.created_at, v.id"
    )))
    .bind(asset.to_string())
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(from_row).collect()
}

/// The edited variants of `assets`, a few hundred at a time.
pub async fn edited(pool: &Pool, assets: &[AssetId]) -> AppResult<Vec<EditVariant>> {
    let mut out = Vec::new();
    for chunk in assets.chunks(500) {
        let marks: Vec<String> = (1..=chunk.len()).map(|n| format!("${n}")).collect();
        let sql = format!(
            "{SELECT} WHERE v.edited AND v.asset_id IN ({}) ORDER BY v.asset_id, v.created_at, v.id",
            marks.join(", ")
        );
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for asset in chunk {
            query = query.bind(asset.to_string());
        }
        let rows = query.fetch_all(pool).await.map_err(db_err)?;
        for row in &rows {
            out.push(from_row(row)?);
        }
    }
    Ok(out)
}

pub async fn by_id(pool: &Pool, id: EditVariantId) -> AppResult<Option<EditVariant>> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!("{SELECT} WHERE v.id = $1")))
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    row.as_ref().map(from_row).transpose()
}

pub async fn create(
    pool: &Pool,
    asset: AssetId,
    name: &str,
    recipe: Option<&EditRecipe>,
    max_variants: usize,
) -> AppResult<EditVariant> {
    let now = now();
    let id = EditVariantId::new();
    let mut tx = write_tx(pool).await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM edit_variants WHERE asset_id = $1")
        .bind(asset.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
    if usize::try_from(count).unwrap_or(usize::MAX) >= max_variants {
        return Err(AppError::Conflict(format!(
            "a medium can have at most {max_variants} variants"
        )));
    }
    let head = i64::from(recipe.is_some());
    let edited = recipe.is_some_and(|r| !r.is_identity());
    sqlx::query(
        "INSERT INTO edit_variants (id, asset_id, name, name_key, head, latest, edited, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $5, $6, $7, $7)",
    )
    .bind(id.to_string())
    .bind(asset.to_string())
    .bind(name)
    .bind(key(name))
    .bind(head)
    .bind(edited)
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(name_taken)?;
    if let Some(recipe) = recipe {
        insert_revision(&mut tx, id, 1, recipe, &now).await?;
    }
    let variant = fetch(&mut tx, id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(variant)
}

async fn insert_revision(
    tx: &mut Transaction<'_, Db>,
    id: EditVariantId,
    number: u32,
    recipe: &EditRecipe,
    now: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO edit_revisions (variant_id, number, recipe, edited, created_at) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id.to_string())
    .bind(i64::from(number))
    .bind(to_json(recipe)?)
    .bind(!recipe.is_identity())
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub async fn save(
    pool: &Pool,
    id: EditVariantId,
    revision: u64,
    recipe: &EditRecipe,
    max_revisions: u32,
) -> AppResult<EditVariant> {
    let now = now();
    let mut tx = write_tx(pool).await?;
    let variant = current(&mut tx, id, revision).await?;
    let next = variant.head + 1;
    // The redo branch ends here.
    sqlx::query("DELETE FROM edit_revisions WHERE variant_id = $1 AND number > $2")
        .bind(id.to_string())
        .bind(i64::from(variant.head))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    insert_revision(&mut tx, id, next, recipe, &now).await?;
    sqlx::query("DELETE FROM edit_revisions WHERE variant_id = $1 AND number <= $2")
        .bind(id.to_string())
        .bind(i64::from(next.saturating_sub(max_revisions)))
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    sqlx::query(
        "UPDATE edit_variants SET head = $2, latest = $2, edited = $3, revision = revision + 1, updated_at = $4
         WHERE id = $1",
    )
    .bind(id.to_string())
    .bind(i64::from(next))
    .bind(!recipe.is_identity())
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    let variant = fetch(&mut tx, id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(variant)
}

pub async fn step(pool: &Pool, id: EditVariantId, revision: u64, step: EditStep) -> AppResult<EditVariant> {
    let mut tx = write_tx(pool).await?;
    let variant = current(&mut tx, id, revision).await?;
    let head = match step {
        EditStep::Undo if variant.can_undo() => variant.head - 1,
        EditStep::Redo if variant.can_redo() => variant.head + 1,
        EditStep::Undo => return Err(AppError::InvalidInput("there is nothing to undo".into())),
        EditStep::Redo => return Err(AppError::InvalidInput("there is nothing to redo".into())),
    };
    let edited: bool = if head == 0 {
        false
    } else {
        sqlx::query_scalar("SELECT edited FROM edit_revisions WHERE variant_id = $1 AND number = $2")
            .bind(id.to_string())
            .bind(i64::from(head))
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?
    };
    sqlx::query(
        "UPDATE edit_variants SET head = $2, edited = $3, revision = revision + 1, updated_at = $4 WHERE id = $1",
    )
    .bind(id.to_string())
    .bind(i64::from(head))
    .bind(edited)
    .bind(now())
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    let variant = fetch(&mut tx, id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(variant)
}

pub async fn rename(pool: &Pool, id: EditVariantId, revision: u64, name: &str) -> AppResult<EditVariant> {
    let mut tx = write_tx(pool).await?;
    current(&mut tx, id, revision).await?;
    sqlx::query(
        "UPDATE edit_variants SET name = $2, name_key = $3, revision = revision + 1, updated_at = $4 WHERE id = $1",
    )
    .bind(id.to_string())
    .bind(name)
    .bind(key(name))
    .bind(now())
    .execute(&mut *tx)
    .await
    .map_err(name_taken)?;
    let variant = fetch(&mut tx, id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(variant)
}

pub async fn delete(pool: &Pool, id: EditVariantId, revision: u64) -> AppResult<AssetId> {
    let mut tx = write_tx(pool).await?;
    let variant = current(&mut tx, id, revision).await?;
    for sql in [
        "DELETE FROM edit_revisions WHERE variant_id = $1",
        "DELETE FROM edit_variants WHERE id = $1",
    ] {
        sqlx::query(sql)
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    Ok(variant.asset_id)
}

pub async fn history(pool: &Pool, id: EditVariantId) -> AppResult<Vec<EditRevision>> {
    let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM edit_variants WHERE id = $1")
        .bind(id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    if exists.is_none() {
        return Err(AppError::NotFound(format!("edit variant {id}")));
    }
    let rows =
        sqlx::query("SELECT number, edited, created_at FROM edit_revisions WHERE variant_id = $1 ORDER BY number DESC")
            .bind(id.to_string())
            .fetch_all(pool)
            .await
            .map_err(db_err)?;
    rows.iter()
        .map(|row| {
            Ok(EditRevision {
                number: u32::try_from(get::<i64>(row, "number")?).map_err(|_| corrupt("number", "out of range"))?,
                edited: get::<bool>(row, "edited")?,
                created_at: parse_ts("created_at", &get::<String>(row, "created_at")?)?,
            })
        })
        .collect()
}
