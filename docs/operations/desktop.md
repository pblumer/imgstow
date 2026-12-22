# Installing the desktop app (beta)

The desktop app keeps its catalog on this computer and opens folders, network shares and S3 storage (ADR 0068, ADR 0069). The media tools libvips and FFmpeg make the thumbnails and previews:
- the Linux packages bring them;
- on Windows and macOS you install them yourself in this early beta.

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

1. Install the media tools:

   ```powershell
   winget install --id Gyan.FFmpeg -e
   winget install --id libvips.libvips -e
   ```

   FFmpeg is found on its own. libvips comes as an archive: copy the files from its `bin` folder (`vips.exe`, `vipsthumbnail.exe`, `vipsheader.exe` and the DLLs beside them) into `%APPDATA%\imgstow.desktop\tools`. Create the folder if it does not exist.
2. Install `imgstow_<version>_x64_en-US.msi`. The installer is not signed, so Windows warns: choose **More info → Run anyway**.
3. Start imgstow. Once the tools are found, the sidebar no longer names them.

## macOS (early beta, macOS 12 or newer)

1. Install the media tools with [Homebrew](https://brew.sh):

   ```sh
   brew install vips ffmpeg
   ```

2. Open `imgstow_<version>_universal.dmg` and drag imgstow into Applications.
3. The app is not notarized. The first time, Control-click it, choose **Open**, then **Open** again. Alternatively, allow it under **System Settings → Privacy & Security**.

The app finds the Homebrew tools in `/opt/homebrew/bin` (Apple silicon) or `/usr/local/bin` (Intel).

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
