//! Runs external media tools (libvips, ffmpeg) as isolated subprocesses.
//!
//! Error mapping: a failing tool run (non-zero exit) is `Unsupported`, i.e.
//! a property of the content that may be remembered; a missing tool or a
//! timeout is `Unavailable` and must not be remembered as a content failure.
//!
//! Untrusted media is decoded in a child process so that a decoder crash or
//! hang cannot take down the application. Every call uses an argument list (no
//! shell), a closed stdin, a timeout, bounded output capture and
//! kill-on-drop.

use imgstow_application::{AppError, AppResult};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// Upper bound of captured stdout/stderr per call.
pub const MAX_OUTPUT_BYTES: usize = 4 << 20;

#[derive(Debug)]
pub struct ToolOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
}

/// Runs `program` with `args`; fails on spawn errors, a non-zero exit status
/// or when `timeout` elapses (the child is killed).
pub async fn run(program: &Path, args: &[OsString], timeout: Duration) -> AppResult<ToolOutput> {
    run_with_env(program, args, &[], timeout).await
}

/// [`run`] with additional environment variables, e.g.
/// [`crate::limits::vips_env`].
pub async fn run_with_env(
    program: &Path,
    args: &[OsString],
    env: &[(&str, &str)],
    timeout: Duration,
) -> AppResult<ToolOutput> {
    let name = program
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env("VIPS_WARNING", "0")
        .envs(env.iter().copied())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => AppError::Unavailable(format!("{name} is not installed")),
            _ => AppError::Internal(format!("{name} could not be started: {e}")),
        })?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let work = async {
        let (out, err, status) = tokio::join!(read_bounded(&mut stdout), read_bounded(&mut stderr), child.wait());
        let (out, err) = (out.and_then(|o| err.map(|e| (o, e))))
            .map_err(|e| AppError::Internal(format!("{name}: reading output failed: {e}")))?;
        let status = status.map_err(|e| AppError::Internal(format!("{name}: {e}")))?;
        Ok::<_, AppError>((status, out, err))
    };
    let (status, stdout, stderr) = tokio::time::timeout(timeout, work)
        .await
        .map_err(|_| AppError::Unavailable(format!("{name} did not finish within {} s", timeout.as_secs())))??;
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    if !status.success() {
        return Err(AppError::Unsupported(format!("{name} failed: {}", summarize(&stderr))));
    }
    Ok(ToolOutput { stdout, stderr })
}

/// Reads up to [`MAX_OUTPUT_BYTES`] and discards the rest, so that a chatty
/// child never blocks on a full pipe.
async fn read_bounded<R: tokio::io::AsyncRead + Unpin>(reader: &mut R) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    (&mut *reader)
        .take(MAX_OUTPUT_BYTES as u64)
        .read_to_end(&mut out)
        .await?;
    tokio::io::copy(reader, &mut tokio::io::sink()).await?;
    Ok(out)
}

/// First meaningful line of a tool's error output, without library warnings.
pub fn summarize(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.contains("VIPS-WARNING") && !l.starts_with("(process:"))
        .take(2)
        .collect::<Vec<_>>()
        .join(" / ")
        .chars()
        .take(300)
        .collect()
}

/// A path that libvips will open literally.
///
/// libvips interprets a trailing `[...]` in a file name as load options, so a
/// file named `x.jpg[shrink=8]` would be misread. For such names a symbolic
/// link with a neutral name is created in a private temporary folder. The
/// original is only read through the link, never modified.
pub struct VipsPath {
    path: PathBuf,
    _dir: Option<tempfile::TempDir>,
}

impl VipsPath {
    pub fn new(file: &Path) -> AppResult<Self> {
        let name = file.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        if !name.contains('[') && !name.contains(']') {
            return Ok(Self {
                path: file.to_path_buf(),
                _dir: None,
            });
        }
        let dir = tempfile::Builder::new()
            .prefix("imgstow-vips-")
            .tempdir()
            .map_err(|e| AppError::Internal(format!("temporary folder: {e}")))?;
        let ext = file
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ext: String = ext
            .split('[')
            .next()
            .unwrap_or("")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let link = dir.path().join(format!("source.{ext}"));
        symlink(file, &link).map_err(|e| AppError::Internal(format!("temporary link: {e}")))?;
        Ok(Self {
            path: link,
            _dir: Some(dir),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    // Symlinks need a privilege on Windows; fall back to a hard link, which
    // still shares (and never changes) the original data.
    std::os::windows::fs::symlink_file(target, link).or_else(|_| std::fs::hard_link(target, link))
}

/// Locates a tool: an explicit directory first (bundled tools), then `PATH`.
pub fn find_tool(name: &str, bundled_dir: Option<&Path>) -> PathBuf {
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    if let Some(dir) = bundled_dir {
        let candidate = dir.join(&file);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(file)
}

/// Runs `program args` and returns the first output line, for diagnostics.
pub async fn tool_version(program: &Path, args: &[&str]) -> AppResult<String> {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let out = run(program, &args, Duration::from_secs(10)).await?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text
        .lines()
        .chain(out.stderr.lines())
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    // "ffmpeg version n9.1 Copyright (c) ..." -> "ffmpeg version n9.1"
    let line = line.split(" Copyright").next().unwrap_or(line);
    Ok(line.trim().chars().take(200).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn missing_tool_is_unsupported() {
        let err = run(Path::new("imgstow-no-such-tool"), &[], Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(
            matches!(err, AppError::Unavailable(_)),
            "a missing tool is not a content failure: {err:?}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn decoders_run_with_untrusted_loaders_blocked_except_for_raw() {
        async fn probe(format: imgstow_domain::MediaFormat) -> String {
            let script = "printf %s:%s \"$VIPS_BLOCK_UNTRUSTED\" \"$VIPS_CONCURRENCY\"";
            let args = ["-c".into(), script.into()];
            let env = crate::limits::vips_env(format);
            let out = run_with_env(Path::new("sh"), &args, env, Duration::from_secs(5))
                .await
                .unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        }
        assert_eq!(probe(imgstow_domain::MediaFormat::Jpeg).await, "1:2");
        // RAW needs libvips' LibRaw loader, which libvips itself marks untrusted.
        assert_eq!(probe(imgstow_domain::MediaFormat::Dng).await, ":2");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn timeout_kills_the_child() {
        let started = std::time::Instant::now();
        let err = run(Path::new("sleep"), &["5".into()], Duration::from_millis(200))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("did not finish"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn non_zero_exit_reports_stderr() {
        let args = ["-c".into(), "echo boom >&2; exit 3".into()];
        let err = run(Path::new("sh"), &args, Duration::from_secs(5)).await.unwrap_err();
        assert!(err.to_string().contains("boom"), "{err}");
    }

    #[test]
    fn summary_drops_library_noise() {
        let s = "\n(process:1): VIPS-WARNING **: unable to load openslide\nVipsJpeg: Premature end of file\n";
        assert_eq!(summarize(s), "VipsJpeg: Premature end of file");
    }

    #[cfg(unix)]
    #[test]
    fn bracket_names_get_a_neutral_link() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.jpg[shrink=2]");
        std::fs::write(&file, b"data").unwrap();
        let safe = VipsPath::new(&file).unwrap();
        assert_ne!(safe.path(), file);
        assert!(safe.path().to_string_lossy().ends_with("source.jpg"));
        assert_eq!(std::fs::read(safe.path()).unwrap(), b"data");
        let plain = dir.path().join("y.jpg");
        assert_eq!(VipsPath::new(&plain).unwrap().path(), plain);
    }
}
