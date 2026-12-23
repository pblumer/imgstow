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
use tokio_util::sync::CancellationToken;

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

/// Longest stdout line passed to the line callback of [`run_cancellable`];
/// the rest of a longer line is dropped.
pub const MAX_LINE_BYTES: usize = 4096;

/// [`run`] for long tool runs (video conversion, VID-01.3): every stdout line
/// goes to `on_line` as it arrives (for progress), and `cancel` kills the
/// child. A cancelled run is `Unavailable` (not a content failure), like a
/// timeout. Stdout is not kept; stderr is bounded as in [`run`].
pub async fn run_cancellable(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    cancel: &CancellationToken,
    mut on_line: impl FnMut(&str) + Send,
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
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => AppError::Unavailable(format!("{name} is not installed")),
            _ => AppError::Internal(format!("{name} could not be started: {e}")),
        })?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let lines = async {
        let mut chunk = [0u8; 8192];
        let mut line: Vec<u8> = Vec::new();
        loop {
            let n = stdout.read(&mut chunk).await?;
            if n == 0 {
                if !line.is_empty() {
                    on_line(&String::from_utf8_lossy(&line));
                }
                return Ok::<_, std::io::Error>(());
            }
            for &byte in &chunk[..n] {
                if byte == b'\n' {
                    on_line(&String::from_utf8_lossy(&line));
                    line.clear();
                } else if line.len() < MAX_LINE_BYTES {
                    line.push(byte);
                }
            }
        }
    };
    let work = async {
        let (lines, err, status) = tokio::join!(lines, read_bounded(&mut stderr), child.wait());
        let err = lines
            .and(err)
            .map_err(|e| AppError::Internal(format!("{name}: reading output failed: {e}")))?;
        let status = status.map_err(|e| AppError::Internal(format!("{name}: {e}")))?;
        Ok::<_, AppError>((status, err))
    };
    let (status, stderr) = tokio::select! {
        result = tokio::time::timeout(timeout, work) => result.map_err(|_| {
            AppError::Unavailable(format!("{name} did not finish within {} s", timeout.as_secs()))
        })??,
        () = cancel.cancelled() => {
            return Err(AppError::Unavailable(format!("{name} was cancelled")));
        }
    };
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    if !status.success() {
        return Err(AppError::Unsupported(format!("{name} failed: {}", summarize(&stderr))));
    }
    Ok(ToolOutput {
        stdout: Vec::new(),
        stderr,
    })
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

/// Locates a tool: an explicit directory first (`--tools-dir`, or the desktop
/// app's own tools folder), then `PATH`, then the folders where package
/// managers put tools that an app started from the desktop may not have on
/// its `PATH` (Homebrew on macOS, winget on Windows), and last the tools
/// shipped beside the program. Installed tools win because they may do more
/// than the shipped ones, which have no HEVC (ADR 0073).
pub fn find_tool(name: &str, tools_dir: Option<&Path>) -> PathBuf {
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    let path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let mut later = well_known_dirs();
    later.extend(shipped_dir());
    locate(&file, tools_dir, &path, &later)
}

/// A tool on `PATH` or nowhere keeps its bare name, which the system resolves.
fn locate(file: &str, first: Option<&Path>, path: &[PathBuf], later: &[PathBuf]) -> PathBuf {
    let there = |dir: &Path| Some(dir.join(file)).filter(|c| c.is_file());
    if let Some(found) = first.and_then(there) {
        return found;
    }
    if path.iter().any(|dir| there(dir).is_some()) {
        return PathBuf::from(file);
    }
    later
        .iter()
        .find_map(|dir| there(dir))
        .unwrap_or_else(|| PathBuf::from(file))
}

/// Tools shipped with the app: `tools` beside the program on Windows
/// (ADR 0073), in the resources of the app bundle on macOS (ADR 0074).
fn shipped_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    if cfg!(windows) {
        Some(dir.join("tools"))
    } else if cfg!(target_os = "macos") {
        // imgstow.app/Contents/MacOS/<program>
        Some(dir.parent()?.join("Resources").join("tools"))
    } else {
        None
    }
}

/// Folders of package managers that a desktop session leaves off `PATH`.
fn well_known_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        // Homebrew on Apple silicon, then on Intel.
        vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")]
    } else if cfg!(windows) {
        // winget's links for command-line packages.
        std::env::var_os("LOCALAPPDATA")
            .map(|local| vec![PathBuf::from(local).join("Microsoft").join("WinGet").join("Links")])
            .unwrap_or_default()
    } else {
        Vec::new()
    }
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

    #[test]
    fn installed_tools_come_before_shipped_ones() {
        let root = tempfile::tempdir().unwrap();
        let dir = |name: &str| {
            let dir = root.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            dir
        };
        let (own, path, known, shipped) = (dir("own"), dir("path"), dir("known"), dir("shipped"));
        let find = || {
            locate(
                "tool",
                Some(&own),
                std::slice::from_ref(&path),
                &[known.clone(), shipped.clone()],
            )
        };
        assert_eq!(find(), Path::new("tool"), "nowhere: the bare name");
        for (dir, found) in [
            (&shipped, shipped.join("tool")),
            (&known, known.join("tool")),
            (&path, PathBuf::from("tool")),
            (&own, own.join("tool")),
        ] {
            std::fs::write(dir.join("tool"), "").unwrap();
            assert_eq!(find(), found);
        }
    }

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

    #[cfg(unix)]
    #[tokio::test]
    async fn long_runs_report_lines_and_stop_when_cancelled() {
        let mut lines = Vec::new();
        let args = [
            "-c".into(),
            "echo progress=1; printf 'out_time_us=5\\nprogress=end'".into(),
        ];
        let cancel = CancellationToken::new();
        run_cancellable(Path::new("sh"), &args, Duration::from_secs(5), &cancel, |l| {
            lines.push(l.to_owned())
        })
        .await
        .unwrap();
        assert_eq!(lines, ["progress=1", "out_time_us=5", "progress=end"]);

        let started = std::time::Instant::now();
        let stop = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stop.cancel();
        });
        let err = run_cancellable(
            Path::new("sleep"),
            &["5".into()],
            Duration::from_secs(10),
            &cancel,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, AppError::Unavailable(ref m) if m.contains("cancelled")),
            "{err}"
        );
        assert!(started.elapsed() < Duration::from_secs(2), "the child is killed");

        let fresh = CancellationToken::new();
        let err = run_cancellable(
            Path::new("sleep"),
            &["5".into()],
            Duration::from_millis(200),
            &fresh,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("did not finish"), "{err}");
        let long = [
            "-c".into(),
            "head -c 10000 /dev/zero | tr '\\0' x; echo; echo ok".into(),
        ];
        let mut lens = Vec::new();
        run_cancellable(Path::new("sh"), &long, Duration::from_secs(5), &fresh, |l| {
            lens.push(l.len())
        })
        .await
        .unwrap();
        assert_eq!(lens, [MAX_LINE_BYTES, 2], "long lines are cut");
    }
}
