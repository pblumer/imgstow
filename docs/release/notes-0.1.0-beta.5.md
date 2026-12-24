imgstow 0.1.0-beta.5 is the fifth public test version of imgstow: a photo and video library that catalogs your media where they are, in folders, on a NAS or in S3 storage, and never changes the originals. It runs as a desktop app, as a server for a household, and as a cloud profile for many households (a local test environment only).

**This is a beta.** Keep your own backup of every photo and video, and do not use imgstow as the only place your library is organised. Windows and macOS are an **early beta**.

- User manual: [English](https://github.com/pblumer/imgstow/blob/v0.1.0-beta.5/docs/manual/en.md), [Deutsch](https://github.com/pblumer/imgstow/blob/v0.1.0-beta.5/docs/manual/de.md)
- [What each platform and operating model offers](https://github.com/pblumer/imgstow/blob/v0.1.0-beta.5/docs/manual/capabilities.md)
- [Test report](https://github.com/pblumer/imgstow/blob/v0.1.0-beta.5/docs/release/test-report-0.1.0-beta.5.md)

## New since 0.1.0-beta.4

- **RAW photos have their date and camera.** Capture time, camera, lens and position are now read from all eight RAW formats; before, only from DNG. Other RAW photos stood in the timeline at the date of their file.
- **Previews have the right colours.** RAW photos of several cameras were much too dark, and photos in Display P3, as current iPhones take them, looked pale. Your originals and exports were never affected.
- **Windows: free disk space is checked** before imports, exports, uploads, unpacking a Google Takeout and offline copies, as on Linux and macOS.
- **macOS: a data folder on a network volume is refused**, because the catalog could be damaged there. Windows does the same, also for mapped drives. Media folders on a NAS work as before.

## Updating from 0.1.0-beta.4

Install the new version over the old one; for the server, back up first as always. The catalog, the export format and the API stay the same.

- **The next scan** reads the metadata of your photos again. RAW photos may move to another place in the timeline.
- **Thumbnails are rendered again** when they are next shown, so the first look through a library is slower.
- **macOS, only if imgstow's own data folder is on a network volume:** the catalog no longer opens. Close imgstow and copy the data folder to a local disk. This also concerns macFUSE volumes.

**Please tell us** if thumbnails are missing in the downloaded macOS app: whether Gatekeeper lets the bundled tools start on every Mac could not be tested. The [self-test](https://github.com/pblumer/imgstow/blob/v0.1.0-beta.5/docs/operations/desktop.md#checking-an-installation) shows which tools imgstow found.

## Downloads

| Platform | File | Media tools |
| --- | --- | --- |
| Arch Linux (x86_64) | `imgstow-0.1.0beta.5-1-x86_64.pkg.tar.zst` | libvips and FFmpeg come as dependencies |
| Debian 13, Ubuntu 24.04 or newer (x86_64, arm64) | `imgstow_0.1.0-beta.5_amd64.deb`, `imgstow_0.1.0-beta.5_arm64.deb` | libvips and FFmpeg come as dependencies |
| Windows (x86_64), early beta | `imgstow_0.1.0-beta.5_x64_en-US.msi` | included, without HEVC |
| macOS 12 or newer (Apple silicon and Intel), early beta | `imgstow_0.1.0-beta.5_universal.dmg` | included, without HEVC |
| Server for Linux (x86_64, arm64) | `imgstow-server-0.1.0-beta.5-linux-<arch>.tar.gz` | install from your distribution |
| Server image (x86_64, arm64) | `docker pull ghcr.io/pblumer/imgstow-server:0.1.0-beta.5` | included |

The [installation guide](https://github.com/pblumer/imgstow/blob/v0.1.0-beta.5/docs/operations/desktop.md) has the steps for each system. The [server guide](https://github.com/pblumer/imgstow/blob/v0.1.0-beta.5/docs/operations/server.md) covers the binary, Docker, HTTPS and PostgreSQL. There is no `latest` tag: name the version.

The files `imgstow-0.1.0-beta.5-<windows|macos>-<vips|ffmpeg>-sources.tar` are the sources of the media tools in the Windows installer and the macOS app. You do not need them to use imgstow.

Each artefact comes with a CycloneDX SBOM (`*.cdx.json`). The packages, archives and the image contain `THIRD-PARTY-NOTICES.txt` with the licence of every bundled component.

## The artefacts are not signed

There are no code-signing certificates yet, so nothing is signed or notarized.
- **Windows:** SmartScreen warns. Choose **More info**, then **Run anyway**.
- **macOS:** Gatekeeper refuses the first start. Then choose **Open Anyway** under **System Settings → Privacy & Security**. Up to macOS 14, Control-click and **Open** works too.

Before you install, compare each download with `SHA256SUMS`:

```sh
sha256sum -c SHA256SUMS --ignore-missing          # Linux
shasum -a 256 -c SHA256SUMS --ignore-missing      # macOS
Get-FileHash .\imgstow_0.1.0-beta.5_x64_en-US.msi # Windows: compare with the line in SHA256SUMS
```

The artefacts are built from the tag `v0.1.0-beta.5` by GitHub Actions (`.github/workflows/release.yml`), installed and self-tested there.

## Version numbers

The version is `0.1.0-beta.5` everywhere, with two exceptions:
- **Windows Installer** has no pre-release versions, so the MSI shows **0.1.5**. Later versions keep increasing: the release `0.1.0` will show as `0.1.99`.
- **pacman** writes `0.1.0beta.5`.

## What is in it

- **Libraries:** reference folders, NAS shares and S3 buckets without copying. Imports from a folder, memory card, Apple Photos export, Google Takeout or another imgstow are checked by checksum and can be resumed.
- **Organising and finding:** ratings, favourites, picks, hierarchical tags, albums, smart albums and a trash. Search, a timeline, a folder tree, a map, and duplicates and similar photos side by side.
- **Editing:** non-destructive photo edits with variants and presets. Videos can be trimmed, muted and converted. Photos and videos can be exported.
- **Leaving imgstow:** the organisation, edits included, is exported in a documented format with XMP sidecars, and a full export also copies the originals. An export can be applied to another installation.
- **Servers:** accounts and roles per library, each person's own stars, share links, HTTPS, PostgreSQL, checked backups and a restore. The restore also works from the desktop app.
- **Languages and themes:** English and German (Switzerland), light and dark.

## Known limits

**Platforms**
- Windows and macOS are an early beta: the installers are unsigned. They are tested on the machines of GitHub only, not on personal computers.
- Checking and restoring a backup is done in a terminal; there is no button for it.

**Media**
- RAW: one camera per format is tested, see the [support matrix](https://github.com/pblumer/imgstow/blob/v0.1.0-beta.5/docs/formats/support-matrix.md#camera-raw). In the viewer, a RAW photo can look darker or flatter than on the camera.
- RAW files need libvips 8.19 with LibRaw. The installers for Windows and macOS bring it. With the older libvips of the server image and of Debian, some RAW files have no preview or only a small one.
- HEIC support depends on how your libvips was built. The tools in the Windows installer and the macOS app show neither HEIC photos nor HEVC videos.
- Animated GIFs show their first frame.
- HEIF Motion Photos and Samsung's trailer format show as still photos.

**Import**
- There is no direct import from the Apple Photos library, no Google Photos Picker, and no direct connection to phones or cameras.
- On a server, archives and XMP sidecars cannot be uploaded through the browser. Put Takeout, Apple and imgstow exports into a media folder of the server.

**Export**
- Not exported: the edit history, unedited variants, each account's own stars and favourites, edit presets (save them as files), accounts, members and share links (these are in the backup).

**Security and privacy**
- No second factor. Anyone who knows an account's name can lock it for 15 minutes with wrong passwords.
- imgstow limits failed sign-ins, setup tokens, share links and the requests of each client address. A flood from many addresses is not stopped: a server reachable from the internet still belongs behind a reverse proxy.
- imgstow does not encrypt the catalog, caches, backups or exports. Exports hold paths and GPS positions.
- Media tools run with your user's rights, without a sandbox.
- One cloud process serves every household; CPU and memory are not limited per household. The cloud profile is not offered as a hosted service.

**Interface**
- Messages of jobs and scan problems are in English. Errors show a German sentence first, then the server's message in English.
- On phones, the editor and the map are not yet adapted to small screens.

The [security review](https://github.com/pblumer/imgstow/blob/v0.1.0-beta.5/docs/security/review-m7.md) lists every known risk and where it is decided.

## Reporting problems

Open an issue at <https://github.com/pblumer/imgstow/issues>, with your version, system and the steps that lead to the problem. Report security problems privately as described in `SECURITY.md`, not in a public issue.

imgstow is free software under the GNU AGPL 3.0 (`AGPL-3.0-only`).
