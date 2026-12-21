//! Checking and restoring backups (OPS-01.1, OPS-01.2, ADR 0061), offline
//! with the server stopped. A restore copies the catalog snapshot into a new
//! data directory only after the backup proved sound: the manifest's size and
//! SHA-256 match, SQLite finds no damage and every table has the rows the
//! manifest lists. Then the catalog is opened (newer migrations run), the
//! sessions are ended and the rows are compared once more.
//!
//! A backup from PostgreSQL (ADR 0063) holds a `pg_dump` archive instead; it
//! is restored with `pg_restore` in one transaction into an empty database.

use anyhow::{Context, bail};
use imgstow_application::backup::{
    BACKUP_FORMAT, BackupManifest, CATALOG_FILE as BACKUP_CATALOG, MANIFEST_FILE, PG_CATALOG_FILE, describe_file,
};
use imgstow_application::s3::Secret;
use imgstow_catalog::{CATALOG_FILE, PostgresCatalog, SqliteCatalog};
use std::collections::BTreeMap;
use std::path::Path;

/// A backup that was checked.
#[derive(Debug, Clone)]
pub struct CheckedBackup {
    pub manifest: BackupManifest,
}

/// The result of a restore.
#[derive(Debug, Clone)]
pub struct RestoreReport {
    pub manifest: BackupManifest,
    /// Schema version after opening (higher than the backup's when this
    /// build has newer migrations).
    pub schema_version: i64,
    pub tables: BTreeMap<String, u64>,
    pub sessions_ended: u64,
}

/// The database a backup comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupDatabase {
    Sqlite,
    Postgres,
}

fn read_manifest(folder: &Path) -> anyhow::Result<BackupManifest> {
    let manifest_path = folder.join(MANIFEST_FILE);
    let bytes = std::fs::read(&manifest_path).with_context(|| format!("cannot read {}", manifest_path.display()))?;
    let manifest: BackupManifest = serde_json::from_slice(&bytes)
        .with_context(|| format!("{} is not an imgstow backup manifest", manifest_path.display()))?;
    if manifest.format != BACKUP_FORMAT {
        bail!(
            "the backup has format {}, this imgstow reads format {BACKUP_FORMAT}",
            manifest.format
        );
    }
    Ok(manifest)
}

/// Which database the backup in `folder` comes from, by its manifest.
pub fn backup_database(folder: &Path) -> anyhow::Result<BackupDatabase> {
    let manifest = read_manifest(folder)?;
    match manifest.catalog.name.as_str() {
        BACKUP_CATALOG => Ok(BackupDatabase::Sqlite),
        PG_CATALOG_FILE => Ok(BackupDatabase::Postgres),
        other => bail!("the manifest names an unexpected catalog file {other}"),
    }
}

/// The catalog file matches the manifest's size and SHA-256.
async fn check_file(folder: &Path, manifest: &BackupManifest) -> anyhow::Result<std::path::PathBuf> {
    let snapshot = folder.join(&manifest.catalog.name);
    let file = describe_file(&snapshot)
        .await
        .with_context(|| format!("cannot read {}", snapshot.display()))?;
    if file.size != manifest.catalog.size || file.sha256 != manifest.catalog.sha256 {
        bail!(
            "{} does not match the manifest (size {} instead of {}, or another SHA-256): the backup was changed or damaged",
            snapshot.display(),
            file.size,
            manifest.catalog.size
        );
    }
    Ok(snapshot)
}

fn check_schema(manifest: &BackupManifest, latest: i64) -> anyhow::Result<()> {
    if manifest.schema_version > latest {
        bail!(
            "the backup comes from a newer imgstow ({}, schema {}); this one knows schema {latest}: update imgstow first",
            manifest.imgstow_version,
            manifest.schema_version
        );
    }
    Ok(())
}

/// Checks a backup folder without changing anything.
pub async fn check_backup(folder: &Path) -> anyhow::Result<CheckedBackup> {
    let manifest = read_manifest(folder)?;
    if backup_database(folder)? == BackupDatabase::Postgres {
        let dump = check_file(folder, &manifest).await?;
        check_schema(&manifest, PostgresCatalog::latest_schema_version())?;
        imgstow_catalog::postgres::check_dump(&dump).await?;
        return Ok(CheckedBackup { manifest });
    }
    let snapshot = check_file(folder, &manifest).await?;
    check_schema(&manifest, SqliteCatalog::latest_schema_version())?;
    let summary = SqliteCatalog::summarize_snapshot(&snapshot).await?;
    if !summary.problems.is_empty() {
        bail!("the catalog in the backup is damaged: {}", summary.problems.join("; "));
    }
    if summary.schema_version != manifest.schema_version {
        bail!(
            "the catalog has schema {}, the manifest says {}",
            summary.schema_version,
            manifest.schema_version
        );
    }
    compare(&manifest.tables, &summary.tables)?;
    Ok(CheckedBackup { manifest })
}

/// Creates the empty catalog database named in `url`, connecting with the same
/// role to its maintenance database `postgres`. Returns the database's name.
pub async fn create_database(url: &Secret) -> anyhow::Result<String> {
    let options = imgstow_catalog::postgres::options(url.expose())?;
    let name = options
        .get_database()
        .context("the connection string names no database")?
        .to_owned();
    imgstow_catalog::postgres::create_database(&options.clone().database("postgres"), &name).await?;
    Ok(name)
}

/// Restores a checked backup from PostgreSQL into the empty database of
/// `url`: `pg_restore` in one transaction, then the catalog is opened (newer
/// migrations run), the sessions are ended and the rows are compared.
pub async fn restore_postgres(folder: &Path, url: &Secret) -> anyhow::Result<RestoreReport> {
    let checked = check_backup(folder).await?;
    if backup_database(folder)? != BackupDatabase::Postgres {
        bail!("this backup comes from SQLite; restore it into a data directory with --data-dir");
    }
    imgstow_catalog::postgres::restore_dump(url.expose(), &folder.join(PG_CATALOG_FILE)).await?;
    let catalog = PostgresCatalog::connect(url.expose()).await?;
    let result = async {
        let sessions_ended = catalog.end_all_sessions().await?;
        let summary = imgstow_catalog::postgres::summarize(&catalog).await?;
        let restored: BTreeMap<String, u64> = summary
            .tables
            .iter()
            .filter(|(name, _)| checked.manifest.tables.contains_key(*name))
            .map(|(name, rows)| (name.clone(), *rows))
            .collect();
        compare(&checked.manifest.tables, &restored)?;
        Ok(RestoreReport {
            manifest: checked.manifest.clone(),
            schema_version: summary.schema_version,
            tables: summary.tables,
            sessions_ended,
        })
    }
    .await;
    catalog.close().await;
    result
}

/// Restores a checked backup into `data_dir`, which must not hold a catalog.
pub async fn restore(folder: &Path, data_dir: &Path) -> anyhow::Result<RestoreReport> {
    let checked = check_backup(folder).await?;
    if backup_database(folder)? != BackupDatabase::Sqlite {
        bail!("this backup comes from PostgreSQL; restore it into the database of IMGSTOW_DATABASE_URL");
    }
    if data_dir.join(CATALOG_FILE).exists() {
        bail!(
            "{} already holds a catalog; restore into a new, empty data directory",
            data_dir.display()
        );
    }
    crate::prepare_data_dir(data_dir)?;
    let target = data_dir.join(CATALOG_FILE);
    std::fs::copy(folder.join(BACKUP_CATALOG), &target)
        .with_context(|| format!("cannot copy the catalog to {}", target.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600))?;
    }
    let result = finish(data_dir, &checked).await;
    if result.is_err() {
        // A half restore must not look like a catalog.
        let _ = std::fs::remove_file(&target);
    }
    result
}

async fn finish(data_dir: &Path, checked: &CheckedBackup) -> anyhow::Result<RestoreReport> {
    let catalog = SqliteCatalog::open(data_dir).await?;
    let sessions_ended = catalog.end_all_sessions().await?;
    let problems = catalog.integrity_check().await?;
    let path = catalog.path().to_path_buf();
    catalog.close().await;
    if !problems.is_empty() {
        bail!("the restored catalog is damaged: {}", problems.join("; "));
    }
    let summary = SqliteCatalog::summarize_snapshot(&path).await?;
    // Newer migrations may add tables; the backup's tables keep their rows.
    let restored: BTreeMap<String, u64> = summary
        .tables
        .iter()
        .filter(|(name, _)| checked.manifest.tables.contains_key(*name))
        .map(|(name, rows)| (name.clone(), *rows))
        .collect();
    compare(&checked.manifest.tables, &restored)?;
    Ok(RestoreReport {
        manifest: checked.manifest.clone(),
        schema_version: summary.schema_version,
        tables: summary.tables,
        sessions_ended,
    })
}

/// Every table of the manifest with the same rows.
fn compare(expected: &BTreeMap<String, u64>, found: &BTreeMap<String, u64>) -> anyhow::Result<()> {
    let differences: Vec<String> = expected
        .iter()
        .filter(|(name, rows)| found.get(*name) != Some(rows))
        .map(|(name, rows)| {
            let got = found.get(name).map_or_else(|| "missing".to_owned(), u64::to_string);
            format!("{name}: {rows} expected, {got} found")
        })
        .collect();
    if differences.is_empty() {
        Ok(())
    } else {
        bail!("the catalog does not match the manifest: {}", differences.join(", "))
    }
}
