//! Credentials of S3 roots (ADR 0047): one file per root in a private folder
//! of the data directory, written atomically, readable only by the user that
//! runs imgstow (mode 0600 in a 0700 folder on Unix). They never reach the
//! catalog, the API, logs or exports. OS keychains are a later option.

use imgstow_application::s3::{S3Credentials, Secret};
use imgstow_application::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Stored {
    access_key_id: String,
    secret_access_key: String,
}

/// File-based secret store.
#[derive(Debug, Clone)]
pub struct SecretFiles {
    dir: PathBuf,
}

impl SecretFiles {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn file(&self, id: &str) -> AppResult<PathBuf> {
        let ok = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !ok {
            return Err(AppError::InvalidInput("invalid credential id".into()));
        }
        Ok(self.dir.join(format!("s3-{id}.json")))
    }

    pub async fn put(&self, id: &str, credentials: &S3Credentials) -> AppResult<()> {
        let file = self.file(id)?;
        let dir = self.dir.clone();
        let bytes = serde_json::to_vec(&Stored {
            access_key_id: credentials.access_key_id.clone(),
            secret_access_key: credentials.secret_access_key.expose().to_owned(),
        })
        .map_err(AppError::internal)?;
        tokio::task::spawn_blocking(move || write_private(&dir, &file, &bytes))
            .await
            .map_err(AppError::internal)?
    }

    pub async fn get(&self, id: &str) -> AppResult<S3Credentials> {
        let file = self.file(id)?;
        let bytes = tokio::fs::read(&file).await.map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                AppError::Unavailable("the credentials of this storage are missing; add the storage again".into())
            }
            _ => AppError::Internal(format!("cannot read stored credentials: {}", e.kind())),
        })?;
        let stored: Stored =
            serde_json::from_slice(&bytes).map_err(|_| AppError::Internal("stored credentials are damaged".into()))?;
        Ok(S3Credentials {
            access_key_id: stored.access_key_id,
            secret_access_key: Secret::new(stored.secret_access_key),
        })
    }

    pub async fn delete(&self, id: &str) -> AppResult<()> {
        let file = self.file(id)?;
        match tokio::fs::remove_file(&file).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(AppError::Internal(format!(
                "cannot remove stored credentials: {}",
                e.kind()
            ))),
        }
    }
}

fn write_private(dir: &Path, file: &Path, bytes: &[u8]) -> AppResult<()> {
    use std::io::Write;
    let io = |e: std::io::Error| AppError::Internal(format!("cannot store credentials: {}", e.kind()));
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(io)?;
    let temp = file.with_extension(format!("tmp-{}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&temp).map_err(io)?;
    out.write_all(bytes).and_then(|()| out.sync_all()).map_err(io)?;
    drop(out);
    std::fs::rename(&temp, file).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn credentials_are_kept_privately_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let store = SecretFiles::new(dir.path().join("secrets"));
        let creds = S3Credentials {
            access_key_id: "AKID".into(),
            secret_access_key: Secret::new("very-secret"),
        };
        store.put("root-1", &creds).await.unwrap();
        let back = store.get("root-1").await.unwrap();
        assert_eq!(back.access_key_id, "AKID");
        assert_eq!(back.secret_access_key.expose(), "very-secret");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.path().join("secrets")), 0o700);
            assert_eq!(mode(&dir.path().join("secrets/s3-root-1.json")), 0o600);
        }
        assert!(store.get("../escape").await.is_err());
        store.delete("root-1").await.unwrap();
        store.delete("root-1").await.unwrap();
        assert!(matches!(store.get("root-1").await, Err(AppError::Unavailable(_))));
    }
}
