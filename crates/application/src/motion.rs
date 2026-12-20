//! Photos that move (MED-01.3, ADR 0045). The video of a Live Photo is an
//! asset of its own and is played like any video. The video inside a Motion
//! Photo is copied once into the cache, checked, and served from there; the
//! JPEG itself is only read.

use crate::error::{AppError, AppResult};
use crate::service::App;
use crate::thumbnails::PlayableVideo;
use imgstow_domain::AssetId;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Largest video taken out of a Motion Photo.
pub const MAX_MOTION_VIDEO_BYTES: u64 = 256 << 20;

impl App {
    /// The video inside a Motion Photo, copied into the cache when first asked.
    pub async fn motion_video_file(&self, asset: AssetId) -> AppResult<PlayableVideo> {
        let detail = self.get_asset(asset).await?;
        let Some(length) = detail.motion_video_bytes else {
            return Err(AppError::NotFound("this photo has no video inside".into()));
        };
        if length > MAX_MOTION_VIDEO_BYTES {
            return Err(AppError::Unsupported("the video inside the photo is too large".into()));
        }
        let (root, relative, sha256, _) = self
            .inner
            .catalog
            .readable_location(asset)
            .await?
            .ok_or_else(|| AppError::Unavailable("no reachable copy of this asset".into()))?;
        if sha256.len() < 2 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::internal("catalog contains an invalid content hash"));
        }
        let output = self.cache_file(root.library_id, &sha256, &format!("{sha256}-motion.mp4"));
        if tokio::fs::metadata(&output).await.ok().map(|m| m.len()) != Some(length) {
            let source = self.inner.storage.local_file(&root, &relative).await?;
            let target = output.clone();
            tokio::task::spawn_blocking(move || extract(&source, length, &target))
                .await
                .map_err(AppError::internal)??;
        }
        crate::thumbnails::touch_later(output.clone());
        Ok(PlayableVideo {
            path: output,
            content_type: "video/mp4",
            size: length,
        })
    }
}

/// Copies the last `length` bytes of `source` to `output` through a hidden
/// temporary file, after checking that an MP4 starts there.
fn extract(source: &Path, length: u64, output: &Path) -> AppResult<()> {
    let mut file =
        std::fs::File::open(source).map_err(|e| AppError::Unavailable(format!("cannot read the photo: {e}")))?;
    let size = file.metadata().map_err(AppError::internal)?.len();
    if length >= size {
        return Err(AppError::Unsupported("the video inside the photo is cut off".into()));
    }
    file.seek(SeekFrom::Start(size - length)).map_err(AppError::internal)?;
    let mut video = Vec::with_capacity(length as usize);
    file.take(length).read_to_end(&mut video).map_err(AppError::internal)?;
    if video.len() as u64 != length || video.get(4..8) != Some(b"ftyp".as_slice()) {
        return Err(AppError::Unsupported(
            "the photo no longer holds the video it announces".into(),
        ));
    }
    let dir = output
        .parent()
        .ok_or_else(|| AppError::internal("cache path without folder"))?;
    std::fs::create_dir_all(dir).map_err(AppError::internal)?;
    let name = output
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp: PathBuf = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut out = std::fs::File::create(&temp).map_err(AppError::internal)?;
    let written = out.write_all(&video).and_then(|()| out.sync_all());
    if let Err(err) = written.and_then(|()| std::fs::rename(&temp, output)) {
        let _ = std::fs::remove_file(&temp);
        return Err(AppError::internal(err));
    }
    Ok(())
}
