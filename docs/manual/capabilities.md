# Capability matrix (0.1.0-beta.2)

This page lists what imgstow offers in each operating model and on each
platform. How to use each capability is in the [user manual](en.md). File
formats are listed in the [support matrix](../formats/support-matrix.md).

**Operating models**
- **Desktop app**: one person on one computer; catalog on this computer, no accounts, the API only on loopback.
  - **Linux** (Arch package, .deb): beta; the packages bring libvips and FFmpeg.
  - **Windows** (MSI) and **macOS** (DMG, macOS 12 or newer): early beta, unsigned. The Windows installer brings libvips and FFmpeg without HEVC (from 0.1.0-beta.3 on); on macOS you install them yourself (Homebrew). See [desktop.md](../operations/desktop.md).
- **Own server**: `imgstow-server` as a Linux binary or Docker image, for a household with accounts. Used from a browser, or from the desktop app's server window. See [server.md](../operations/server.md).
- **Cloud profile**: one server for many households (tenants), each with its own PostgreSQL database and accounts. **In this beta only a local test environment; nothing is hosted for real.** See [cloud.md](../operations/cloud.md).

Legend: ✓ available · — not available · a note says what differs.

## Library and storage

| Capability | Desktop app | Own server | Cloud profile |
| --- | --- | --- | --- |
| Reference folders in place (read-only) | ✓ any local folder you can read | ✓ only folders below a `--media-root` | Only the tenant's own `media` folder on the server (operator side) |
| Network shares and NAS | ✓ through the folder the OS mounts (Linux mount, Windows drive letter, macOS `/Volumes`) | ✓ mounted below a `--media-root` (or into the container) | — for tenants |
| Change detection | ✓ native watcher where the file system reports changes, plus automatic rescans (5 min to 7 days) | ✓ same | ✓ same |
| Offline drives and shares keep their entries | ✓ | ✓ | ✓ |
| S3 storage, own bucket, read-only cataloging | ✓ HTTPS; plain HTTP only on this machine | ✓ HTTPS; plain HTTP in the local network with `--s3-allow-http`; private addresses refused with `--s3-public-endpoints-only` | ✓ public HTTPS endpoints only |
| S3 storage, own bucket, managed (imports go there) | ✓ | ✓ | ✓ public HTTPS endpoints only |
| Provided storage ("Use the storage of this service") | — | — | ✓ when the operator set it up; quotas for bytes and requests per day |
| Copy or move between folders and buckets (transfers) | ✓ | ✓ | ✓ |
| Offline copies (keep media and albums viewable while storage is away) | ✓ stored on this computer | ✓ stored on the server machine | ✓ stored in the tenant's folder on the server (not tested separately) |
| Offline copies of a server's media on the desktop | — | — | — |
| Library check (integrity report) | ✓ | ✓ library administrators | ✓ library administrators |
| Several libraries | One is created at first start | ✓ per account; a library list in the top bar | ✓ |

## Import

| Capability | Desktop app | Own server | Cloud profile |
| --- | --- | --- | --- |
| Managed import with preview, checksum check and resume | ✓ | ✓ editors and administrators | ✓ editors and administrators; refused at the quota limit |
| Import from a memory card, drive or phone folder | ✓ any folder you can read | Only folders below a `--media-root` of the server; otherwise upload | Upload only |
| Upload files from the browser ("Files from this computer"), drag and drop | ✓ | ✓ photos and videos only, up to 64 GiB per file | ✓ same |
| Native phone or camera access (MTP/PTP) | — | — | — |
| Apple Photos export with XMP sidecars, Live Photos | ✓ | ✓ export folder below a `--media-root` (uploads leave sidecars out) | Only through the tenant's `media` folder |
| Apple Photos library directly (PhotoKit) | — | — | — |
| Google Takeout (archives in several parts, or extracted) | ✓ | ✓ archives below a `--media-root` | Only through the tenant's `media` folder |
| Google Photos Picker API | — | — | — |
| imgstow full export into another installation | ✓ | ✓ export folder below a `--media-root` | Only through the tenant's `media` folder |
| Apply an export's organisation to a library | ✓ | ✓ editors and administrators | ✓ |

## Organising and finding

| Capability | Desktop app | Own server | Cloud profile |
| --- | --- | --- | --- |
| Ratings, favourites, picks and rejects, hierarchical tags | ✓ | ✓ | ✓ |
| Own stars and favourites per account | — (one person) | ✓ | ✓ |
| Albums, album folders, manual order, covers | ✓ | ✓ | ✓ |
| Smart albums | ✓ | ✓ | ✓ |
| Trash with retention; deleting files in managed folders on request | ✓ | ✓ purge by library administrators | ✓ |
| Search (names, folders, tags, albums, cameras, lenses) | ✓ SQLite | ✓ SQLite or PostgreSQL | ✓ PostgreSQL |
| Timeline, folder tree, grid and list, filters | ✓ | ✓ | ✓ |
| Viewer: full screen, zoom, slideshow, filmstrip, compare | ✓ | ✓ | ✓ |
| Live Photos and Motion Photos (JPEG) | ✓ | ✓ | ✓ |
| Map, offline outline | ✓ | ✓ | ✓ |
| Map tiles from OpenStreetMap, swisstopo or another provider | ✓ after you choose one | ✓ chosen by a server administrator | ✓ chosen by a tenant's server administrator |
| Identical media (duplicates by checksum) | ✓ | ✓ | ✓ |
| Similar photos (perceptual hash) | ✓ | ✓ | ✓ |
| Read title, description, keywords, rating from XMP, IPTC and sidecars | ✓ | ✓ | ✓ |
| XMP sidecars with imgstow's marks next to managed files (folders and managed buckets) | ✓ | ✓ shared marks only | ✓ shared marks only |

## Editing and export

| Capability | Desktop app | Own server | Cloud profile |
| --- | --- | --- | --- |
| Photo editor (geometry, light, colour, curves, detail), variants, undo across restarts | ✓ | ✓ editors and administrators | ✓ |
| Edit presets, shared as files | ✓ | ✓ | ✓ |
| Video edits (trim, rotate, flip, mute) | ✓ needs FFmpeg | ✓ | ✓ |
| Export of edited photos (JPEG, PNG, TIFF, WebP) | ✓ to any folder outside the library | ✓ to a folder below a `--media-root`, on the server | ✓ to the tenant's `media` folder |
| Export of edited videos (MP4/H.264, WebM/VP9, WebM/AV1) | ✓ formats your FFmpeg can encode | ✓ same, written on the server | ✓ same |
| Export of the organisation (JSON, CSV, XMP), edits included | ✓ | ✓ written on the server | ✓ written in the tenant's folder |
| Full export with every original, checked by checksum | ✓ | ✓ | ✓ |
| Not exported | Edit history, unedited variants, presets (own file), each account's own stars | same | same |

## People and access

| Capability | Desktop app | Own server | Cloud profile |
| --- | --- | --- | --- |
| Accounts, sessions, password changes | — (your computer account protects the app) | ✓ first administrator through a one-time setup link | ✓ setup link per tenant from the operator |
| Roles per library (viewer, editor, administrator) | — | ✓ | ✓ |
| Share links to an album (1–365 days, revocable) | — | ✓ library administrators | ✓ |
| Several people at the same time, changes shown live | — | ✓ | ✓ |
| Second factor, single sign-on (OIDC) | — | — | — |
| Reachable from other machines | — loopback only | ✓ HTTPS with built-in TLS or behind a reverse proxy | ✓ behind the operator's reverse proxy |
| Open a server in a window of its own | ✓ Settings → Servers | — | — |
| Phone and tablet layout, touch gestures | — | ✓ in the browser | ✓ in the browser |

## Catalog, backup and operation

| Capability | Desktop app | Own server | Cloud profile |
| --- | --- | --- | --- |
| Catalog in SQLite | ✓ | ✓ default | — |
| Catalog in PostgreSQL 16 or newer | — | ✓ with `IMGSTOW_DATABASE_URL` | ✓ one database per tenant |
| Backup of the catalog from the settings, checked | ✓ any local folder | ✓ server administrators; below `--backup-root` or a `--media-root` | ✓ tenant administrators; `pg_dump` below the tenant's `backups` folder |
| Check a backup | ✓ `imgstow-desktop --check-backup` (terminal) | ✓ `imgstow-server check-backup` | ✓ operator |
| Restore into a new installation | ✓ `imgstow-desktop --restore` into the app's data folder (terminal) | ✓ `imgstow-server restore` | ✓ operator, per tenant |
| Installers | Arch package, .deb (x86_64, ARM64), MSI, DMG; all unsigned | Linux binary (x86_64, ARM64), Docker image built from the repository, Arch package | Compose test environment in `deploy/cloud` |
| Self-test of an installation | ✓ `imgstow-desktop --self-test` | Health address `/api/v1/health` | Same, per tenant host |
| Performance metrics in the settings | ✓ | ✓ | ✓ |
| Appearance (system, light, dark) | ✓ | ✓ | ✓ |
| Languages | English, Deutsch (Schweiz) | same | same |

## Features that depend on the media tools

imgstow reads EXIF itself. Everything below needs libvips (`vipsthumbnail`,
`vipsheader`) or FFmpeg (`ffmpeg`, `ffprobe`). Without them media are still
cataloged, the sidebar names the missing tools, and media show without
previews.

| Feature | Tool | Linux packages | Windows (early beta) | macOS (early beta) | Server image (Debian) |
| --- | --- | --- | --- | --- | --- |
| Where the tools come from | — | Dependencies of the package | Included; tools you install yourself come first | You: Homebrew (`brew install vips ffmpeg`) | Included (`libvips-tools`, `ffmpeg`) |
| Thumbnails and previews of JPEG, PNG, WebP, TIFF, AVIF, GIF | libvips | ✓ | ✓ | ✓ once installed | ✓ |
| HEIC/HEIF | libvips with libheif and an HEVC decoder (libde265) | Depends on the distribution's libvips | Only with a libvips of your own that has an HEVC decoder | Depends on the Homebrew build | Depends on Debian's libvips |
| Photo editing and photo export | libvips | ✓ | ✓ | ✓ once installed | ✓ |
| Camera RAW (DNG, CR2/CR3, NEF, ARW, RAF, ORF, RW2) | libvips with LibRaw | Cataloged; decoding unverified | Cataloged; decoding unverified | Cataloged; decoding unverified | Cataloged; decoding unverified |
| Video metadata, poster frames | FFmpeg (`ffprobe`, `ffmpeg`) | ✓ | ✓ once installed | ✓ once installed | ✓ |
| Video playback from the original | Browser or system WebView | WebKitGTK; converted preview when it fails | WebView2 | WKWebView | The visitor's browser |
| Converted previews (for videos the browser cannot play) | FFmpeg with `libvpx-vp9` and `libopus` | ✓ when the distribution's FFmpeg has them | Depends on the FFmpeg build | Depends on the FFmpeg build | ✓ |
| Video export MP4 (H.264, AAC) | FFmpeg with `libx264` (on Windows also `h264_mf`), `aac` | Offered when available | Offered when available | Offered when available | Offered when available |
| Video export WebM (VP9, Opus) | FFmpeg with `libvpx-vp9`, `libopus` | Offered when available | Offered when available | Offered when available | Offered when available |
| Video export WebM (AV1, Opus) | FFmpeg with `libsvtav1`, `libopus` | Offered when available | Offered when available | Offered when available | Offered when available |
| Live Photo playback, Motion Photos | FFmpeg for the preview where needed | ✓ | ✓ once installed | ✓ once installed | ✓ |
| Similar photos | libvips (for decoding) | ✓ | ✓ | ✓ once installed | ✓ |

The video export dialog names the formats the installed FFmpeg cannot make.
The details panel names codecs it cannot decode. `imgstow-desktop --self-test
report.json` lists the tools the desktop app found.

## Other platform differences

| Topic | Linux | Windows | macOS |
| --- | --- | --- | --- |
| Data folder of the desktop app | `~/.local/share/imgstow.desktop` | `%APPDATA%\imgstow.desktop` | `~/Library/Application Support/imgstow.desktop` |
| Catalog on a network share refused | ✓ | UNC paths only; mapped drives are not recognised | Not recognised |
| Free space checked before imports and exports | ✓ | — | ✓ |
| Offline copies skip media already on the same disk | ✓ | — every pinned medium is copied | ✓ |
| Installer warnings | — | SmartScreen (unsigned) | Gatekeeper (not notarized) |
