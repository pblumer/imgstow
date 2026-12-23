# Installing the desktop app (beta)

The desktop app keeps its catalog on this computer and opens folders, network shares and S3 storage (ADR 0068, ADR 0069). The media tools libvips and FFmpeg make the thumbnails and previews:
- the Linux packages, the Windows installer (from 0.1.0-beta.3 on) and the macOS app (from 0.1.0-beta.4 on) bring them;
- for older versions you install them yourself.

Until they are found, the sidebar names the missing tools, and photos and videos show without previews.

The downloads are on the project's releases page on GitHub. Compare a file with `SHA256SUMS` before you install it:
- `sha256sum <file>` on Linux;
- `shasum -a 256 <file>` on macOS;
- `Get-FileHash <file>` in PowerShell.

## Linux

**Arch Linux:**

```sh
sudo pacman -U imgstow-<version>-1-x86_64.pkg.tar.zst
```

The package also contains the headless server, `imgstow-server`; see [server.md](server.md).

**Debian 13, Ubuntu 24.04 or newer** (x86_64 or ARM64):

```sh
sudo apt install ./imgstow_<version>_amd64.deb
```

Start imgstow from the application menu, or with `imgstow-desktop`.

## Windows (early beta)

1. Install `imgstow_<version>_x64_en-US.msi`. The installer is not signed, so Windows warns: choose **More info → Run anyway**.
2. Start imgstow. From 0.1.0-beta.3 on, the installer brings libvips and FFmpeg, in the folder `tools` beside the program (ADR 0073).

**iPhone photos and videos (HEIC, HEVC).** The tools in the installer do not decode HEVC, because the format is covered by patents. Such files show without a preview. To see them, install tools that can; imgstow prefers them over its own:
- Videos: `winget install --id Gyan.FFmpeg -e`. imgstow finds it on its own.
- HEIC photos: a libvips built with libheif and an HEVC decoder. Copy the files from its `bin` folder (`vips.exe`, `vipsthumbnail.exe`, `vipsheader.exe` and the DLLs beside them) into `%APPDATA%\imgstow.desktop\tools`. Create the folder if it does not exist.

**On 0.1.0-beta.1 and beta.2** you install both tools yourself: FFmpeg as above, and `winget install --id libvips.libvips -e`, copied into the same folder.

Windows N has no Media Foundation. Without the Media Feature Pack, MP4 export fails there; WebM works.

## macOS (early beta, macOS 12 or newer)

1. Open `imgstow_<version>_universal.dmg` and drag imgstow into Applications. From 0.1.0-beta.4 on, the app brings libvips and FFmpeg, in `imgstow.app/Contents/Resources/tools` (ADR 0074).
2. The app is not notarized. Start it once; macOS refuses. Then choose **Open Anyway** under **System Settings → Privacy & Security** and confirm. Up to macOS 14, Control-click and **Open** works too.

**iPhone photos and videos (HEIC, HEVC).** The app's own tools do not decode HEVC, because the format is covered by patents. Such files show without a preview. To see them, install the tools with [Homebrew](https://brew.sh); imgstow prefers them over its own:

```sh
brew install vips ffmpeg
```

imgstow finds them in `/opt/homebrew/bin` (Apple silicon) or `/usr/local/bin` (Intel). **On 0.1.0-beta.1 to beta.3** you need them in any case.

## Checking an installation

```sh
imgstow-desktop --self-test report.json
```

This starts the app without a window and writes its version and the media tools it found to `report.json`. On Windows, run the program from `C:\Program Files\imgstow`. On macOS, use the program in `imgstow.app/Contents/MacOS`.

## Where the data is

| System | Folder |
| --- | --- |
| Linux | `~/.local/share/imgstow.desktop` |
| Windows | `%APPDATA%\imgstow.desktop` |
| macOS | `~/Library/Application Support/imgstow.desktop` |

Back up the catalog from the app. The originals stay where they are. The app checks and restores a backup with its own program (`--check-backup`, `--restore`): see [backup.md](backup.md#the-desktop-app).
