//! Checking and restoring backups (OPS-01.1, OPS-01.2, ADR 0061), offline
//! with the server stopped. A restore copies the catalog snapshot into a new
//! data directory only after the backup proved sound: the manifest's size and
//! SHA-256 match, SQLite finds no damage and every table has the rows the
//! manifest lists. Then the catalog is opened (newer migrations run), the
//! sessions are ended and the rows are compared once more.

use anyhow::{Context, bail};
use imgstow_application::backup::{
    BACKUP_FORMAT, BackupManifest, CATALOG_FILE as BACKUP_CATALOG, MANIFEST_FILE, describe_file,
};
use imgstow_catalog::{CATALOG_FILE, SqliteCatalog};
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

/// Checks a backup folder without changing anything.
pub async fn check_backup(folder: &Path) -> anyhow::Result<CheckedBackup> {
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
    if manifest.catalog.name != BACKUP_CATALOG {
        bail!(
            "the manifest names an unexpected catalog file {}",
            manifest.catalog.name
        );
    }
    let snapshot = folder.join(BACKUP_CATALOG);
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
    let latest = SqliteCatalog::latest_schema_version();
    if manifest.schema_version > latest {
        bail!(
            "the backup comes from a newer imgstow ({}, schema {}); this one knows schema {latest}: update imgstow first",
            manifest.imgstow_version,
            manifest.schema_version
        );
    }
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

/// Restores a checked backup into `data_dir`, which must not hold a catalog.
pub async fn restore(folder: &Path, data_dir: &Path) -> anyhow::Result<RestoreReport> {
    let checked = check_backup(folder).await?;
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
