# imgstow user manual (0.1.0-beta.4)

This manual is for people who use imgstow: in the desktop app, or in a browser
connected to an imgstow server. It describes what the beta does today.

Deeper guides for the people who install and run imgstow:
- [Installing the desktop app](../operations/desktop.md)
- [Running the server](../operations/server.md)
- [Operating the cloud profile](../operations/cloud.md)
- [Backing up and restoring](../operations/backup.md)
- [What each platform and operating model offers](capabilities.md)

## Contents

1. [About this beta](#about-this-beta)
2. [First installation](#first-installation)
3. [Finding your way around](#finding-your-way-around)
4. [Folders](#folders)
5. [Network shares and NAS](#network-shares-and-nas)
6. [S3 storage](#s3-storage)
7. [Importing](#importing)
8. [Apple Photos and Google Photos](#apple-photos-and-google-photos)
9. [Organising](#organising)
10. [Viewing, searching and the map](#viewing-searching-and-the-map)
11. [Duplicates and similar photos](#duplicates-and-similar-photos)
12. [Editing photos and videos](#editing-photos-and-videos)
13. [Exporting](#exporting)
14. [Accounts, roles and sharing](#accounts-roles-and-sharing)
15. [Moving and copying between storage](#moving-and-copying-between-storage)
16. [Backup](#backup)
17. [Restore](#restore)
18. [Portability: leaving imgstow or moving your installation](#portability-leaving-imgstow-or-moving-your-installation)
19. [Settings](#settings)
20. [Keyboard shortcuts](#keyboard-shortcuts)
21. [Troubleshooting](#troubleshooting)
22. [Limits of this beta](#limits-of-this-beta)

## About this beta

imgstow is a library for your photos and videos. It catalogs them where they
are: in folders on your computer, on a NAS, or in S3 storage. You can rate,
tag, sort into albums, search, edit and export them.

imgstow comes in three forms that share the same interface:
- **The desktop app** for Linux, Windows and macOS. It keeps its catalog on your computer and needs no account.
- **An own server** for a household, used in a browser or from the desktop app. Everyone gets an account.
- **The cloud profile**, one server for many households. In this beta it runs only as a local test environment.

Things to know before you start:
- **This is a beta.** Version 0.1.0-beta.4 is a public test version. On Windows and macOS it is an early beta: the installers are not signed.
- **Your originals are never changed.** imgstow only reads the files in folders you add. Ratings, tags, albums and edits live in imgstow's catalog. The only files imgstow writes are the copies it makes into folders it manages for you, the XMP sidecars next to those copies, and the exports and backups you ask for.
- **Back up.** Keep a backup of your originals and of the catalog, see [Backup](#backup).

**Reporting problems.** Open an issue in the project's GitHub repository,
<https://github.com/pblumer/imgstow>. Name your version, your system and the
steps that lead to the problem. Report security problems privately to the
repository owner on GitHub, not in a public issue (see `SECURITY.md`).

## First installation

### Install the desktop app

The downloads are on the project's releases page on GitHub. Each system has its
own steps; [desktop.md](../operations/desktop.md) describes them in detail.

- **Linux:** the Arch package and the .deb package (Debian 13, Ubuntu 24.04 or newer) bring the media tools libvips and FFmpeg with them.
- **Windows (early beta):** install the MSI. From 0.1.0-beta.3 on it brings libvips and FFmpeg; for older versions see [desktop.md](../operations/desktop.md). Windows warns because the installer is not signed: choose **More info → Run anyway**.
- **macOS (early beta, macOS 12 or newer):** open the DMG and drag imgstow into Applications. From 0.1.0-beta.4 on the app brings libvips and FFmpeg; for older versions see [desktop.md](../operations/desktop.md). The app is not notarized, so macOS refuses the first start: then choose **Open Anyway** under **System Settings → Privacy & Security**.

Compare every download with `SHA256SUMS` before you install it.

### Set up your first library

When imgstow starts without a library, it shows **Set up your library**.

1. Enter a **Library name**, or keep **My photos**.
2. Enter the **Folder with photos and videos**. In the desktop app, **Choose folder…** opens your system's folder dialog.
3. Choose **Add folder and start scanning**.

The first photos appear while the scan runs. You can also choose **Skip for now**
and add folders later.

### Set up a server for the first time

Someone who runs the server (see [server.md](../operations/server.md)) starts it
once. On its first start the server prints a setup link with a one-time token.

1. Open the setup link in a browser. imgstow shows **Set up imgstow**.
2. If the **Setup token** field is empty, paste the token from the link (the part after `#setup=`).
3. Enter **Your name**, a **User name** and a **Password** (at least 10 characters), and **Repeat the password**.
4. Choose **Create administrator**.
5. You are signed in. Set up your first library as described above.

On a server, a folder must lie inside one of the media folders the server was
started with (`--media-root`). The folder field names them.

### Sign in to a server

Open the server's address in a browser and enter your **User name** and
**Password**. After too many wrong passwords imgstow makes you wait a few
minutes.

### Open a server from the desktop app

1. Open **Settings** and go to **Servers**.
2. Enter a **Name** and the **Address (https://…)**, then choose **Add server**.
3. Choose **Open**. The server opens in a window of its own, with its name and address in the title. Sign in there.

The desktop app checks that the address answers, is imgstow, fits this version,
and has a certificate your computer trusts. Self-signed certificates are
refused. Nothing passes between a server window and the libraries on your
computer unless you export or import it yourself.

## Finding your way around

The window has four parts:
- **The sidebar** on the left: **All media**, **Favourites**, **Map**, **Duplicates**, **Similar photos**, **Trash**, the **Folders** of the library, **Albums**, **Smart albums** and **Tags**. Below the folders are **Add folder**, **Add S3 storage**, **Import…** and **Export…**.
- **The top bar:** the library (a list if you belong to several), **Settings**, the **Details panel** button and, on a server, **Sign out**.
- **The grid** in the middle, with the view settings above it.
- **The status bar** at the bottom: running jobs with their progress, **Show problems** and the **Job history**.

On a phone the sidebar is behind the **Menu** button. A tap opens a photo; a
long press starts selecting, and the bar at the bottom offers **Organize** and
**Done**.

### Select media

- Click a medium to select it. Shift-click selects a range; Ctrl-click (Cmd-click on a Mac) adds or removes one.
- Ctrl+A (Cmd+A) selects everything in the view.
- Double-click or press Enter to open the viewer.
- The details panel shows the selected medium, or what you can change for the whole selection.

## Folders

imgstow knows two kinds of folders:
- **Referenced folders** (marked **read-only**): imgstow catalogs the files where they are. It never writes, moves or deletes anything in them.
- **Managed folders** (marked **managed**): imgstow copies imports into them and may write XMP sidecars and delete files there when you ask it to. See [Importing](#importing).

### Add a folder

1. In the sidebar, choose **Add folder**.
2. Enter the folder, or choose **Choose folder…** in the desktop app.
3. Choose **Add and scan**.

The desktop app can add any folder you can read. A server accepts only folders
inside its media folders.

### Scan a folder again

Hover over the folder in the sidebar and choose **Scan {folder} again**. Scans
are incremental: only new and changed files are read. While a scan runs, the
status bar offers **Pause scan**, **Resume scan** and **Cancel scan**. An
interrupted scan can be resumed.

### Choose which files are cataloged

1. Hover over the folder in the sidebar and choose **Scan rules of {folder}**.
2. Under **Only include**, enter patterns such as `*.jpg`. Leave it empty for every photo and video.
3. Under **Leave out**, enter files or folders, such as `Private` or `**/Exports/**`.
4. Choose **Save**, or **Save and scan**.

One pattern per line. `*` matches within a name, `**` across folders, `?` one
character. Letter case is ignored. Media already in the catalog that a rule
leaves out stay as they are.

### Rescan automatically

In the same dialog, choose under **Rescan automatically**: **No, only when
asked**, **Every 15 minutes**, **Every hour**, **Every 6 hours** or **Once a day**.
Where the file system reports changes, imgstow also picks them up a few
seconds after they happen. The interval covers the rest, such as network
shares.

### Look at one folder

Choose a folder in the sidebar to see its media. The folder tree shows the real
subfolders. **Include subfolders** adds the media of all subfolders to the view.

### Problems while scanning

A file that cannot be read stays in the catalog with a placeholder. After the
scan, **Show problems ({count})** in the status bar lists every file with its
reason. The **Job history** keeps the recent scans, imports and exports.

## Network shares and NAS

imgstow reads a NAS through the folder your operating system mounts:
- **Linux:** mount the share, for example under `/mnt/nas`, and add that folder.
- **Windows:** map the share to a drive letter and add a folder on it.
- **macOS:** connect to the server in the Finder and add the folder below `/Volumes`.
- **Server:** mount the share on the server machine inside a media folder (`--media-root`), or mount it into the container.

What happens when the share is not reachable:
- Its media keep their ratings, tags and albums. They show as **Not available**.
- The folder is shown as offline. imgstow does not mark the files as missing.
- When the share is back, scan the folder again.

Recommendations:
- Set **Rescan automatically** for shares. Network file systems often do not report changes.
- Keep the catalog itself on a local disk. On Linux imgstow refuses a data folder on a network share. On Windows (mapped drives) and macOS it cannot tell, so the choice is yours.
- To view media while the share is away, keep them offline (see [Offline copies](#keep-media-offline)).

## S3 storage

imgstow can catalog photos and videos in an S3 bucket (Amazon S3 or an
S3-compatible service), or store imports there.

### Add a bucket

1. In the sidebar, choose **Add S3 storage**.
2. Fill in:
   - **Endpoint**: leave empty for Amazon S3. For other services, enter their address, for example `https://s3.example.ch`.
   - **Bucket**, and optionally a **Folder in the bucket (optional)**, a **Region (optional)** and a **Name (optional)**.
   - **Access key ID** and **Secret access key**. A read-only key is enough for cataloging.
   - **Path-style addressing (most S3-compatible services)** if your service needs it.
3. Decide on **Import into this storage (managed)**:
   - **Off:** imgstow only reads the objects and never changes them.
   - **On:** imgstow copies imports into the bucket and may delete what it wrote there. The bucket or folder must be empty, and the key must be allowed to write and delete.
4. Choose **Check, add and scan**.

imgstow checks the key by listing the bucket before it saves it. The secret is
stored on the machine that runs imgstow, never in the catalog, and never shown
again.

Rules for addresses:
- `https://` is required, except for the machine imgstow runs on.
- A NAS or local S3 server in your home network is allowed by default.
- A server can be started so that it refuses private addresses (`--s3-public-endpoints-only`), or allows plain HTTP in the local network (`--s3-allow-http`).
- In the cloud profile, your own buckets must be on public HTTPS addresses.

### Enter the credentials again

After a restore, or when the key changed:
1. Open **Scan rules of {folder}** for the storage.
2. Under **Credentials**, enter the key.
3. Choose **Check and save credentials**, then scan the storage again.

### Use the storage of the service (cloud profile)

When the operator of a cloud installation provides storage, the S3 dialog shows
**Use the storage of this service**. One click sets it up as managed storage
for the library. You never see its key. **Settings → Storage of this service**
shows how much you use and the limits. When a limit is reached, uploads and
imports are refused; nothing is deleted.

## Importing

An import copies photos and videos into a managed folder or managed bucket. The
source is only read, never changed or emptied.

### Set up a folder for imports

The first time you choose **Import…**, imgstow asks for a **Folder for imported
media**: an empty folder, or a new folder inside an existing one. Choose **Set
up folder**. You can also use a managed S3 storage as the target.

### Import from a memory card or folder

1. Insert the card or connect the drive.
2. Choose **Import…** in the sidebar.
3. If you have several managed folders, choose the target under **Copy into**.
4. Under **Import from**, choose **A folder (memory card, drive, phone folder)** and enter or choose the folder.
5. Under **Organize copies**, choose **By year and month**, **By year, month and day**, **By year** or **All in one folder**.
6. Choose **Prepare preview**. Nothing is copied yet.
7. Check the preview: **Found**, **Will be copied** and **Left out**. Use **Show** to list **To copy**, **Duplicates** or **Problems**.
8. Choose **Import {count} files**.

Each file is copied, checked by its SHA-256 checksum and only then shown in the
library. Files already in the library are left out. A name that is taken gets a
number. You can close the dialog with **Continue in the background**. If the
import is interrupted, open **Import…** again and choose **Continue import**;
nothing is copied twice. **Discard plan** drops a preview you do not want.

On a server, the source folder must also be inside a media folder of the
server. To import from your own computer, upload the files instead.

### Import files from your computer or phone

1. Choose **Import…**, then **Files from this computer**.
2. Choose **Choose files…**, or drop photos and videos onto the area. You can also drop files anywhere on the window.
3. Choose **Upload and prepare preview**, check the preview and start the import.

Files that are not photos or videos are left out with a notice.

### Phones and cameras

imgstow has no direct device connection. Connect the phone or camera as a drive
or with **File transfer**, then import its DCIM folder. On Linux, the file
manager mounts phones below `/run/user/…/gvfs`. On a Mac, import from an iPhone
with Image Capture or Photos first.

### Live Photos and Motion Photos

A Live Photo (a photo and a short video with the same name) and a Motion Photo
(a JPEG with an embedded video) appear as one medium marked **Live**. In the
viewer, **Play motion** plays the video. Imports keep the pair together.

## Apple Photos and Google Photos

### Import from Apple Photos

imgstow imports folders exported from Apple Photos. It does not read the Photos
library directly.

1. In Photos on your Mac, select the photos and choose **File → Export → Export Unmodified Original**.
2. Turn on **Export IPTC as XMP**. Each photo then gets an XMP sidecar with the time, place, title, caption and keywords you set in Photos.
3. Export into a folder.
4. In imgstow, choose **Import…**, choose that folder and continue as for any folder.

The preview says how many files bring an XMP sidecar. The sidecars are copied
next to the imported files. Live Photos stay paired. Not imported: `.AAE` edit
files, albums and edits made in Photos. To keep edits from Photos, export the
edited versions as well.

The same works with sidecars from Lightroom, darktable or digiKam.

On a server, put the export folder inside a media folder of the server and
import it as a folder. **Files from this computer** accepts only photos and
videos, so the sidecars would stay behind.

### Import a Google Takeout export

1. At Google Takeout, export Google Photos. You get one or more archives (`takeout-….zip` or `.tgz`).
2. Put all parts in one folder. Do not extract them; an extracted export works too.
3. In imgstow, choose **Import…** and choose that folder.
4. imgstow recognises the **Google Takeout export** and extracts the archives safely. The preview shows how many media have JSON data, how many albums and favourites come along, and what was in the Google Photos trash (left out).
5. Start the import.

Capture time, place and description come from the JSON data only where the
file has none. Albums and favourites are set after the copy, and the extracted
archives are removed then.

On a server, the archives must be in a folder inside a media folder of the
server. They cannot be uploaded with **Files from this computer**.

## Organising

All changes in this chapter go into the catalog. The files in referenced
folders are never changed.

### Rate, mark and tag

Select one or more media and open the details panel:
- **Rating**: 0 to 5 stars, or **No rating**.
- **Favourite**.
- **Pick or reject**: **Pick**, **Reject** or **None**.
- **Tags**: type a tag and choose **Add tag**. Use `/` for levels, for example `Travel/Italy`. **Remove from selection** removes a tag from all selected media.

Keys: 0–5 for stars, F for favourite, P for pick, X for reject, U for no flag.

When you change several media, imgstow first asks **Change {count} media?** and
then **Apply**. If someone else changed one of them in the meantime, **Changed
elsewhere** offers **Apply anyway** or **Keep as is**.

On a server, your stars and favourites are your own. Others see their own
marks, or the library's shared marks where they set none.

### Where marks are kept

For media in managed folders, imgstow also writes rating, favourite, flag and
tags into an XMP sidecar next to the file. It merges them with what other
programs wrote there. The details panel says for each file where its marks are.
In referenced folders the marks stay in the catalog.

The details panel also shows what the file itself says: title, description,
keywords, creator, copyright and the rating in the file. imgstow reads these
from the file or its XMP sidecar and does not change them.

### Albums

- **New album** and **New folder** (for album folders) are in the sidebar under **Albums**.
- To add media, select them and choose **Add to album** in the details panel.
- **Remove from this album** takes a medium out of the album only.
- In an album, sort by **Album order** and drag media to a new place, or use **Move to the beginning** and **Move to the end**.
- **Use as album cover** chooses the cover.
- Open an album's **Edit {name}** button to rename, move or **Delete** it. The media stay in the library.

### Smart albums

A smart album shows every medium that meets its criteria. Choose **New smart
album** and pick any of: **Media type**, **File formats**, **Capture period**,
**Cameras**, **Lenses**, **Capture location**, **Only favourites**, picks or
rejects, **Tags (all of them)**, **Availability**, **Edits**, **Storage
locations** and **Import source**. The dialog shows how many media match right
now.

### Trash

- **Move to trash** (or the Delete key) hides media everywhere. They keep their ratings, tags and albums.
- In **Trash**, **Restore** brings them back.
- Media stay in the trash for 30 days by default. Change it with **Keep for** in the trash view.
- **Remove for good** and **Empty trash** remove media from the catalog. This cannot be undone.

Files stay where they are. Only for media in managed folders can you tick
**Also delete their {count} files in managed folders ({size})**. Files in referenced folders are
never deleted. A file that changed since it was cataloged is left in place.

## Viewing, searching and the map

### Browse

Above the grid you choose:
- **Show**: **All media**, **Photos** or **Videos**.
- **Sort**: **Newest first**, **Oldest first**, or **Album order** in albums.
- **View**: **Grid** or **List**.
- **Group by**: year, month, day or no groups.
- **Rating**, **Marks** and **Storage** filters. On a narrow screen they are behind **Filters**.

**Settings → Thumbnail size** changes the size of the tiles.

### The viewer

Double-click a medium or press Enter. The viewer offers **Zoom in**, **Zoom out**,
**Full screen**, **Start slideshow**, **Filmstrip**, **Edit** and video
playback. Select exactly two media and press Enter to see them side by side
(**Compare**).

Videos play from the original when your browser or WebView can play them.
Otherwise imgstow converts them into a preview first (**Converting the video so
it can be played here …**). The details say how a video is played and name
codecs your FFmpeg cannot decode.

### Search

Type into **Search** and press Enter. imgstow searches file and folder names,
tags, albums, cameras and lenses, ignoring case and accents. Every word must
occur. Search combines with all filters. Esc clears the search.

### The map

**Map** shows the media that have a GPS position. By default only the outline of
the world is shown, and nothing is loaded from the internet.

To use a real map:
1. Choose **Choose a map…** in the map, or open **Settings → Map**.
2. Choose **OpenStreetMap (worldwide)**, **swisstopo (Switzerland)** or **Other provider** (a tile URL and a credit).
3. Choose **Use this provider** and reload the page.

Your browser then loads map tiles from that provider, which can see roughly
which places you look at. The positions of your photos are never sent. On a
server, only a server administrator can change the map provider.

## Duplicates and similar photos

### Identical media

**Duplicates** lists media with exactly the same content (same checksum).
1. For each group, choose which one to **Keep**. imgstow suggests one.
2. Leave **Keep rating, favourite, tags and albums of the others** on to carry the organisation over.
3. Choose **Keep, {count} to trash**, or **Apply choice for {count} groups**.

Mark a group as **Intended** if you want the copies. The others go to the trash,
where you can restore them. Files are not touched.

### Similar photos

**Similar photos** finds resized or edited copies and pictures of a series.
Choose **Nearly the same** or **Similar** under **How alike**. Nothing is chosen
for you: tick what you do not need and move it to the trash, or choose
**Checked, keep all**.

## Editing photos and videos

Editing never changes the original. imgstow keeps a recipe of your edits and
renders the result when it is needed.

### Edit a photo

1. Open the photo in the viewer and choose **Edit** (or press E).
2. Use the **Adjustments**:
   - **Geometry**: **Rotate left**, **Rotate right**, **Flip horizontally**, **Flip vertically**, **Crop** with an **Aspect ratio**, **Straighten**.
   - **Light**: **Auto tone**, **Exposure**, **Contrast**, **Highlights**, **Shadows**, **Whites**, **Blacks**.
   - **Colour**: **Black and white**, **Temperature**, **Tint**, **Saturation**, **Vibrance**.
   - **Curves**: per channel; click to add a point, drag to move it, double-click to remove it.
   - **Detail**: **Sharpen**, **Noise reduction**, **Vignette**.
3. The **Histogram** follows your changes. Hold **Before**, or the `\` key, to see the original.
4. Choose **Close editor**. Your edit is saved as you work.

**Undo** and **Redo** work across restarts. **Reset all** goes back to the
original.

### Variants

A photo can have several edits. Choose **New variant** to start another one, and
switch between them under **Variant**. **Delete variant** removes one for good.

### Presets

A preset keeps the look: light, colour, curves and detail. Crop and rotation
stay with each photo.
- In the editor: **Save as preset…**, apply one under **Presets**, or **Export** and **Import…** a preset file to share it.
- For many photos: select them and choose **Apply preset…** in the details panel. Each photo can be undone in the editor.

### Edit a video

Open a video and choose **Edit**:
- **Trim**: set **Start** and **End**, or use **Start here** and **End here** at the player's position (keys I and O). **Play clip** plays the result.
- Turn and flip the video with **Rotate left**, **Rotate right**, **Flip horizontally** and **Flip vertically**.
- **Remove the sound** under **Sound**.

The edit is applied when you export the video.

## Exporting

imgstow writes every export into a new folder. On a server, that folder is on
the server machine, inside one of its media folders. It must lie outside the
library's own folders.

### Export edited photos

1. Select photos and choose **Export photos…** in the details panel, or **Export…** in the editor.
2. Choose the **Format**: **JPEG**, **PNG (lossless)**, **TIFF (lossless)** or **WebP**.
3. Choose the **Size** (**Full size**, a long edge or **Custom…**) and, where it applies, the **Quality** or **16 bits per channel**.
4. Decide whether to write **Rating, keywords and capture time as an XMP file next to each picture**, and whether to **Include the location (GPS)**.
5. Enter the folder and choose **Export**.

Colours are converted to sRGB. Pictures are never enlarged. A new folder
`imgstow-photos-…` holds the results.

### Export videos

1. Select videos and choose **Export videos…**.
2. Choose the **Format**: **MP4 (H.264, AAC)**, **WebM (VP9, Opus)** or **WebM (AV1, Opus)**. imgstow offers only what your FFmpeg can make.
3. Choose **Size**, **Quality** and **Keep the sound**.
4. Choose **Export**.

Each video is converted with its edit. Failed videos can be tried again.

### Export the organisation of a library

**Export…** in the sidebar writes the organisation into a folder
`imgstow-export-…`:
- ratings, favourites, picks and rejects, tags, albums and smart albums;
- capture time, technical data and every file location with its checksum;
- the edits of each photo and video (since 0.1.0-beta.0);
- JSON, CSV and one XMP sidecar per file, for other programs.

Options:
- **Include media in the trash**.
- **Include the originals (full export)**: copies every photo and video into the export and checks each copy by its checksum. You need as much free space as the library takes.

The format is documented in [export-v1.md](../formats/export-v1.md).

### Apply an export to a library

You can take the organisation of an export into a library that has the same
photos, for example after reinstalling.
1. Choose **Export…**, then **Apply an export…**.
2. Choose the **Export folder** (the one with `manifest.json`).
3. Under **Ratings, favourites and picks**, choose **Only where this library has none (recommended)** or **Take them from the export, replacing this library's**.
4. Choose **Show preview**, check it, and choose **Apply**.

Media are found by their content, also after renames and moves. Nothing is
removed.

## Accounts, roles and sharing

The desktop app has no accounts: whoever uses your computer account uses your
library. This chapter applies to servers and the cloud profile.

### Accounts (server administrators)

Under **Settings → Accounts**, a server administrator can:
- **Add account** with a **Name**, a **User name** and a **Password**, optionally as **Administrator**;
- **Enable** or **Disable** an account;
- **Make administrator** or **Remove administrator**;
- **Set password** for someone who forgot theirs;
- **Sign out everywhere**.

A server administrator manages accounts, not photos. To see a library, they
need to be a member of it like anybody else.

### Your own account

Under **Settings → Account** you can **Change password** and see **Where you are
signed in**. **Sign out there** ends a session on another device.

### People in a library

Each library has members with one role:

| Role | May |
| --- | --- |
| **Viewer** | look, set their own stars and favourites, export |
| **Editor** | also import, organise, edit and move to the trash |
| **Administrator** | also manage storage, scan rules, the trash, share links and people |

Whoever creates a library is its administrator. Under **Settings → People in
this library**, an administrator uses **Add person** (by user name), changes the
**Role** or chooses **Remove**. Anyone can **Leave library**. A library always
keeps at least one administrator.

### Share an album with a link

Library administrators can show an album to people without an account.
1. Open the album and choose its **Edit {name}** button.
2. Under **Share links**, set **Valid for days (1 to 365)**.
3. Optionally turn on **Allow saving pictures** and **Show where media were taken**.
4. Choose **Create link**, then **Copy**.

The address is shown only once. Whoever has it sees the album: pictures only,
read-only, without file names, tags or ratings. Saved pictures are previews of at
most 2048 pixels without metadata; originals never leave through a link. Choose
**Revoke** to end a link at once.

## Moving and copying between storage

With at least one managed folder or managed bucket you can copy media to it.

1. Select media and choose **Copy to storage…** in the details panel, or choose **Copy storage…** in the sidebar for everything in one storage.
2. Under **Copy into**, choose the target.
3. Under **Afterwards**, choose **Keep the originals where they are (a second copy)** or **Delete the originals there (move)**.
4. Choose **Prepare**, check the numbers, and choose **Start**.

Every copy is checked against the checksum in the catalog. A move deletes the
source only in managed storage, only after the copy is verified, and only if
the file did not change. Referenced folders are never changed: their media keep
both copies. An interrupted transfer can be continued.

### Keep media offline

Media on a NAS, a drive or a bucket can stay viewable while that storage is not
reachable.
- Select media and choose **Keep offline**, or open an album and choose **Keep this album offline**. Media added to the album later are kept too.
- **Stop keeping offline** ends it.
- **Settings → Offline copies and storage** shows what is stored and free space, and offers **Sync now**.

The copies are stored on the machine that runs imgstow: your computer for the
desktop app, the server machine for a server.

## Backup

imgstow's backup saves the **catalog**: libraries, folders and buckets, ratings,
tags, albums, smart albums, edits, presets, accounts, members, share links and
settings. It does **not** save your photos and videos. Back those up yourself,
with the tools of your disk, NAS or storage provider.

### Make a backup

1. Open **Settings → Backup**. On a server, only server administrators see it.
2. Enter the **Folder for the backup**.
3. Choose **Back up now**.

imgstow writes a new folder `imgstow-backup-…`, checks it and shows its size,
rows and checksum. You can keep working while it runs.

Where backups may go:
- **Desktop app:** any local folder. Choose a folder on another disk.
- **Server:** a folder inside a backup folder (`--backup-root`) or a media folder of the server.

Not included: S3 credentials (enter them again after a restore) and sessions
(everyone signs in again). imgstow does not encrypt backups and never deletes
old ones.

Keep three copies, on two kinds of storage, one of them in another place
(3-2-1). See [backup.md](../operations/backup.md) for checking backups,
scheduled backups and PostgreSQL.

### Check the library

**Settings → Library check** compares the library with its folders and reports
missing, changed and unknown files and folders that cannot be reached. Turn on
**Also compare file contents (reads every file; slow)** to find damaged files.
Choose **Check now**. The check only reads; each finding comes with a hint.

## Restore

A restore makes a catalog from a backup. It never writes over an existing
catalog. It checks the backup first and stops, leaving nothing behind, if
anything does not match. A backup from a newer imgstow is refused: install the
same or a newer version first.

### Restore the desktop app

1. Quit imgstow.
2. Rename the app's data folder, for example to `imgstow.desktop-old`:
   - Linux: `~/.local/share/imgstow.desktop`
   - Windows: `%APPDATA%\imgstow.desktop`
   - macOS: `~/Library/Application Support/imgstow.desktop`
3. In a terminal, check the backup, then restore it. The app writes a report to the file you name:

   ```sh
   imgstow-desktop --check-backup <backup folder> check.json
   imgstow-desktop --restore <backup folder> restore.json
   ```

   On Windows, run the program from `C:\Program Files\imgstow\imgstow-desktop.exe`; on macOS from `/Applications/imgstow.app/Contents/MacOS/imgstow-desktop`.
4. Start imgstow.
5. Make the originals available at the same paths as before.
6. For every S3 storage, enter the credentials again (see [S3 storage](#enter-the-credentials-again)).
7. Scan the folders and run the **Library check**.

Keep the old folder until the restored app works.

### Restore a server

The server restores into a new, empty data folder (or an empty PostgreSQL
database) with `imgstow-server restore`; everyone signs in again afterwards.
The steps, also for Docker, are in [backup.md](../operations/backup.md#restoring).

## Portability: leaving imgstow or moving your installation

Your photos and videos stay ordinary files in your folders and buckets at all
times. imgstow adds nothing to referenced folders.

### Take everything to another program

1. Choose **Export…** and turn on **Include the originals (full export)**.
2. Choose **Export**.

The export folder holds every original, checked by its checksum, plus your
organisation as JSON, CSV and XMP sidecars that other photo programs read
(rating, keywords, capture time). Favourites, flags and albums are in imgstow's
own XMP namespace and in the JSON files. The format is documented in
[export-v1.md](../formats/export-v1.md).

### Move to another computer or server

**With a full export** (works between desktop, server and cloud):
1. On the old installation, make a full export.
2. Copy the export folder to the new machine. On a server, put it inside a media folder.
3. On the new installation, choose **Import…** and choose the export folder. imgstow recognises it as **imgstow export of «{name}»**.
4. Start the import. Only originals listed in the export with the right checksum are copied. Ratings, tags, albums, smart albums and edits are applied afterwards; media from the old trash are left out.

**With a backup** (same kind of installation, same paths): restore the backup on
the new machine and make the originals available at the same paths. See
[Restore](#restore).

### What does not travel with an export

- the edit history (undo and redo) and unedited variants;
- each account's own stars and favourites (only the library's shared marks are exported);
- edit presets (export them from the editor as files);
- accounts, members and share links (they are in the backup).

## Settings

**Settings** in the top bar holds:
- **Account**, **Accounts** and **People in this library** (on a server);
- **Backup**;
- **Servers** (desktop app only);
- **Appearance**: **System**, **Light** or **Dark**;
- **Language**: **Automatic**, English or Deutsch (Schweiz);
- **Thumbnail size** and **Reset view settings**;
- **Map**;
- **Performance**: workers, cache use and timings;
- **Offline copies and storage**, and **Storage of this service** in the cloud profile;
- **Library check**;
- the licence and a link to the **Source code**.

## Keyboard shortcuts

These keys work when no text field has the focus.

**Grid**

| Key | Action |
| --- | --- |
| Arrow keys, Page Up, Page Down, Home, End | Move the selection |
| Shift + arrow keys | Select a range |
| Ctrl+A (Cmd+A) | Select everything in the view |
| Esc | Clear the selection |
| Enter | Open the viewer; with two media selected, compare them |
| 0–5 | Set the rating |
| F | Favourite on or off |
| P / X / U | Pick / reject / no flag |
| Delete or Backspace | Move to the trash (in the trash: remove for good) |

**Viewer**

| Key | Action |
| --- | --- |
| Left / Right arrow | Previous / next medium |
| Home / End | First / last medium |
| + / - | Zoom in / out |
| 0 | Fit the picture again |
| F | Full screen |
| S | Start or stop the slideshow |
| M | Play the motion of a Live Photo or Motion Photo |
| E | Edit |
| Esc | Leave full screen, then close the viewer |

**Editors**

| Key | Action |
| --- | --- |
| Ctrl+Z (Cmd+Z) | Undo |
| Ctrl+Y (Cmd+Y) | Redo |
| `\` (hold) | Show the original (photos) |
| I / O | Set the start / end of the clip (videos) |
| Esc | Close the editor |

**Map:** arrow keys move the map, + and - zoom. **Search:** Enter searches, Esc
clears.

## Troubleshooting

### Photos show no preview

When libvips or FFmpeg are not found, the sidebar shows **Media tools** and
says what does not work without each of them. Install them as described in
[desktop.md](../operations/desktop.md), then restart imgstow. To see what the app
finds, run `imgstow-desktop --self-test report.json`.

The viewer shows **No preview** for a file it cannot show, and the editor says
why. A single file without a preview may be damaged or in a format your libvips
cannot read. HEIC needs libvips built with libheif and an HEVC decoder. RAW
files are cataloged, but decoding them is not verified. See the
[support matrix](../formats/support-matrix.md).

### A video does not play

- **This video cannot be played: no decoder installed for {codecs}.** Your FFmpeg lacks the decoder. Install a fuller FFmpeg.
- **This video needs a converted copy to be played here.** Choose **Convert**.
- **The video could not be converted: {error}**. Choose **Try again**, or check **Show problems** for the reason.

### A folder shows as offline or its media as not available

Connect the drive or share and scan the folder again. If a different drive is
mounted at the same place, imgstow notices and does not mix them up
(**Other folder at this place** in the **Library check**).

### Files are missing or changed

Run **Settings → Library check**. For missing files, restore them from a backup
or scan the folder to record them as missing. For changed files, scan the
folder again.

### An S3 storage cannot be read

Common S3 errors are explained in plain words when you add a bucket. A wrong
key, a missing bucket and an unreachable service give different messages. After
a restore, enter the credentials again.

### "This page does not fit the imgstow server"

The web page and the server have different versions. Reload the page. If that
does not help, update the older of the two.

### "The server cannot be reached"

You see what was loaded, but nothing can be changed until the server is back.
Check the server and your network, then reload.

### Too many sign-in attempts

After several wrong passwords an account is locked for a few minutes. Wait, then
try again. An administrator can **Set password** for you.

### The setup token is not valid

Use the newest link the server printed. Each start without an administrator
prints a new token, unless the server was given a fixed one.

### Error messages

In German, an error starts with a sentence in German. The exact message of the
imgstow service follows, in English, so that you can quote it in a report.
Messages of jobs and scan problems are in English.

### Something was changed elsewhere

When two people change the same medium, album or edit, imgstow shows the current
state and asks before it applies yours. Nothing is overwritten silently.

### A job reports problems

Choose **Show problems** in the status bar, or open the **Job history**. Each
problem names the file and the reason.

## Limits of this beta

**Installation and platforms**
- Windows and macOS are an early beta. The installers are not signed or notarized, so Windows SmartScreen and macOS Gatekeeper warn.
- On Windows imgstow does not check free disk space before imports and exports.
- macOS network mounts and mapped Windows drives are not recognised as network storage. Keep the catalog on a local disk.
- Checking and restoring a backup are commands in a terminal; there is no button for it in the app.

**Media**
- RAW formats are cataloged; decoding is not verified for any camera.
- HEIC depends on how your libvips was built. The tools that come with the Windows and macOS apps show neither HEIC photos nor HEVC videos, the usual formats of iPhones; [desktop.md](../operations/desktop.md) says how to add them.
- Animated GIFs show their first frame.
- Motion Photos in HEIF and Samsung's trailer format show as still photos.
- Video formats beyond MP4, MOV, WebM, MKV and AVI are not read.

**Import**
- No direct import from the Apple Photos library; use an export with XMP sidecars.
- No Google Photos Picker; use Google Takeout.
- No direct connection to phones and cameras (MTP/PTP); use the folder your system offers.

**Accounts and servers**
- No second factor for accounts. Anyone who knows an account's name can lock it for 15 minutes with wrong passwords.
- imgstow limits failed sign-ins, setup tokens and share links, and in remote mode the requests of each client address (3000 a minute by default). A flood from many addresses is not stopped: a server reachable from the internet still belongs behind a reverse proxy (see [server.md](../operations/server.md)).
- The desktop app cannot keep a server's media offline on your computer.
- The cloud profile runs only as a local test environment. Deleting a tenant is not available.

**Privacy and data**
- imgstow does not encrypt the catalog, caches or backups. Keep them on an encrypted disk.
- Exports hold absolute paths and GPS positions; a full export holds every photo. Treat them like the photos themselves.
- The edit history, unedited variants and each account's own stars and favourites are not exported.
- Media tools run with your user's rights, without a sandbox.
- There is no face or people recognition.
- On phones, the editor and the map are not adapted to small screens yet.

The full list of known risks is in the
[security review](../security/review-m7.md).
