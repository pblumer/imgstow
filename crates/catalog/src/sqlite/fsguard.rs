//! Refuses to place the SQLite catalog on a network file system.
//!
//! SQLite relies on POSIX advisory locks and on write ordering guarantees that
//! SMB/CIFS, NFS and FUSE network mounts do not reliably provide; a catalog on
//! such a share can be corrupted by concurrent access or a dropped connection.
//!
//! - Linux: the type of the mount in `/proc/self/mountinfo`.
//! - macOS: every volume that the system does not flag as local (`MNT_LOCAL`),
//!   the same flag SQLite looks at. This includes macFUSE volumes.
//! - Windows: UNC paths. The caller passes a canonical path, and Windows resolves
//!   a mapped drive letter to its share (`\\?\UNC\server\share`), so mapped
//!   drives are recognised without a call of their own.
// The parser is platform independent and unit-tested everywhere, but only Linux calls it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::path::Path;

/// File system types that must not hold the catalog.
const REMOTE_FS_TYPES: &[&str] = &[
    "nfs",
    "nfs4",
    "cifs",
    "smb3",
    "smbfs",
    "ncpfs",
    "afs",
    "ceph",
    "glusterfs",
    "9p",
    "fuse.sshfs",
    "fuse.rclone",
    "fuse.s3fs",
    "fuse.gcsfuse",
    "fuse.davfs",
    "davfs",
    "fuse.glusterfs",
];

/// Returns the file system type when `dir` lies on a network file system.
/// `dir` must be canonical.
pub fn remote_fs_type(dir: &Path) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
        let fs_type = fs_type_for(&mountinfo, dir)?;
        is_remote(&fs_type).then_some(fs_type)
    }
    #[cfg(windows)]
    {
        is_unc(&dir.to_string_lossy()).then(|| "smb (UNC path)".to_owned())
    }
    #[cfg(target_os = "macos")]
    {
        /// `MNT_LOCAL` of `<sys/mount.h>`: the volume is stored on this machine.
        const MNT_LOCAL: u32 = 0x1000;
        let stat = rustix::fs::statfs(dir).ok()?;
        (stat.f_flags & MNT_LOCAL == 0).then(|| {
            let name = stat.f_fstypename.iter().take_while(|c| **c != 0);
            name.map(|c| char::from(*c as u8)).collect()
        })
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = dir;
        None
    }
}

/// `\\server\share\…` or its verbatim form `\\?\UNC\server\share\…`; local
/// verbatim paths (`\\?\C:\…`) and device paths are not UNC.
#[cfg_attr(not(windows), allow(dead_code))]
fn is_unc(path: &str) -> bool {
    let upper = path.to_ascii_uppercase();
    if let Some(rest) = upper.strip_prefix(r"\\?\") {
        return rest.starts_with(r"UNC\");
    }
    upper.starts_with(r"\\") && !upper.starts_with(r"\\.\")
}

fn is_remote(fs_type: &str) -> bool {
    REMOTE_FS_TYPES.contains(&fs_type)
}

/// Finds the type of the mount with the longest mount point containing `dir`.
/// `dir` must be canonical.
fn fs_type_for(mountinfo: &str, dir: &Path) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for line in mountinfo.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let Some(mount_point) = left.split(' ').nth(4) else {
            continue;
        };
        let Some(fs_type) = right.split(' ').next() else {
            continue;
        };
        let mount_point = unescape_octal(mount_point);
        if dir.starts_with(Path::new(&mount_point)) {
            let depth = Path::new(&mount_point).components().count();
            // Later entries over-mount earlier ones at the same depth.
            if best.as_ref().is_none_or(|(d, _)| depth >= *d) {
                best = Some((depth, fs_type.to_owned()));
            }
        }
    }
    best.map(|(_, t)| t)
}

/// mountinfo escapes space, tab, newline and backslash as `\ooo`.
fn unescape_octal(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && (b'0'..=b'3').contains(&bytes[i + 1])
            && bytes[i + 2..i + 4].iter().all(|b| (b'0'..=b'7').contains(b))
        {
            let code = (bytes[i + 1] - b'0') * 64 + (bytes[i + 2] - b'0') * 8 + (bytes[i + 3] - b'0');
            out.push(code);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {

    /// Startup would be refused on every machine if this were wrong.
    #[test]
    fn a_local_folder_is_not_remote() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(dir.path()).unwrap();
        assert_eq!(remote_fs_type(&dir), None);
    }

    #[test]
    fn unc_paths_are_recognised() {
        assert!(is_unc(r"\\nas\photos\imgstow"));
        assert!(is_unc(r"\\?\UNC\nas\photos"));
        assert!(!is_unc(r"\\?\C:\Users\me"));
        assert!(!is_unc(r"C:\Users\me"));
        assert!(!is_unc(r"\\.\pipe\x"));
        assert!(!is_unc("/home/me"));
    }

    use super::*;

    const SAMPLE: &str = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
40 22 0:35 / /home rw,relatime shared:2 - btrfs /dev/nvme0n1p3 rw
51 40 0:50 / /home/pat/NAS\\040Share rw,relatime shared:30 - cifs //nas/photos rw,vers=3.1.1
52 22 0:51 / /mnt/nfs rw,relatime shared:31 - nfs4 nas:/export rw
";

    #[test]
    fn picks_the_deepest_mount() {
        assert_eq!(
            fs_type_for(SAMPLE, Path::new("/home/pat/data")).as_deref(),
            Some("btrfs")
        );
        assert_eq!(fs_type_for(SAMPLE, Path::new("/var/lib")).as_deref(), Some("ext4"));
        assert_eq!(
            fs_type_for(SAMPLE, Path::new("/mnt/nfs/catalog")).as_deref(),
            Some("nfs4")
        );
    }

    #[test]
    fn handles_escaped_mount_points_and_component_boundaries() {
        assert_eq!(
            fs_type_for(SAMPLE, Path::new("/home/pat/NAS Share/x")).as_deref(),
            Some("cifs")
        );
        // "/mnt/nfsx" is not below "/mnt/nfs".
        assert_eq!(fs_type_for(SAMPLE, Path::new("/mnt/nfsx")).as_deref(), Some("ext4"));
    }

    #[test]
    fn classifies_remote_types() {
        assert!(is_remote("cifs"));
        assert!(is_remote("fuse.sshfs"));
        assert!(!is_remote("btrfs"));
        assert!(!is_remote("fuse.gocryptfs"));
    }
}
