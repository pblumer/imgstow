//! EDIT-01 export with every real adapter: photos of a scanned folder are
//! edited, exported in each format and checked on disk. Originals stay
//! byte-identical, nothing is written into the library folder and an export
//! never replaces a file. Skips with a notice when libvips is missing, unless
//! IMGSTOW_REQUIRE_MEDIA_TOOLS=1.

use imgstow_application::edit::EditStep;
use imgstow_application::model::{
    AssetChanges, AssetVersion, ExportKind, ExportStatus, Job, PageStart, TimelineFilter,
};
use imgstow_application::photo_export::{PhotoEncoding, PhotoExportItem, PhotoExportRequest, PhotoFormat};
use imgstow_application::preset::{ApplyPresetRequest, PRESET_FILE_FORMAT, PresetUpdate};
use imgstow_application::{App, AppConfig, AppError, FolderPolicy};
use imgstow_catalog::SqliteCatalog;
use imgstow_domain::{AssetId, EditRecipe, JobId, JobStatus, LibraryId, TagPath};
use imgstow_media::{MediaRenderer, RenderTools};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use imgstow_storage::FilesystemStorage;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

fn tools_present() -> bool {
    let ok = ["vipsthumbnail", "vipsheader", "vips"].iter().all(|t| {
        Command::new(t)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if !ok {
        assert!(
            std::env::var("IMGSTOW_REQUIRE_MEDIA_TOOLS").as_deref() != Ok("1"),
            "media tools are required but missing"
        );
        eprintln!("skipping: libvips tools are not installed");
    }
    ok
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let meta = fs::symlink_metadata(e.path()).unwrap();
            if meta.is_dir() {
                stack.push(e.path());
            } else {
                out.insert(e.path(), (fs::read(e.path()).unwrap(), meta.modified().unwrap()));
            }
        }
    }
    out
}

fn header(file: &Path, field: &str) -> String {
    let out = Command::new("vipsheader")
        .arg("-f")
        .arg(field)
        .arg(file)
        .env("VIPS_WARNING", "0")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

async fn wait(app: &App, job: JobId) -> Job {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let j = app.get_job(job).await.unwrap();
        if j.status.is_terminal() {
            return j;
        }
        assert!(Instant::now() < deadline, "job did not finish");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

struct Setup {
    app: App,
    library: LibraryId,
    media: tempfile::TempDir,
    out: tempfile::TempDir,
    _data: tempfile::TempDir,
    photo: AssetId,
    twin: AssetId,
    video: AssetId,
}

async fn setup() -> Setup {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/media");
    let media = tempfile::tempdir().unwrap();
    for name in ["exif-full-rot6.jpg", "photo.avif", "video-rot90.mp4"] {
        fs::copy(fixtures.join(name), media.path().join(name)).unwrap();
    }
    // A second photo with the same stem as the first: names must stay unique.
    fs::create_dir(media.path().join("sub")).unwrap();
    fs::copy(
        fixtures.join("exif-full-rot6.jpg"),
        media.path().join("sub/EXIF-FULL-ROT6.jpeg"),
    )
    .unwrap();
    let data = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let app = App::new(
        Arc::new(SqliteCatalog::open(&data.path().join("db")).await.unwrap()),
        Arc::new(FilesystemStorage::new()),
        Arc::new(MediaMetadataReader::new(MetadataTools::discover(None))),
        Arc::new(MediaRenderer::detect(RenderTools::discover(None)).await),
        AppConfig {
            folder_policy: FolderPolicy::AnyLocalFolder,
            cache_dir: data.path().join("cache"),
            thumbnail_concurrency: 2,
            scan_concurrency: 4,
            cache_budget_bytes: 0,
            upload_dir: None,
        },
    );
    let library = app.create_library("Photos").await.unwrap().id;
    let root = app
        .add_referenced_folder(library, media.path().to_str().unwrap())
        .await
        .unwrap();
    let job = app.start_scan(root.id).await.unwrap();
    assert_eq!(wait(&app, job.id).await.status, JobStatus::Succeeded);
    let page = app
        .list_assets(library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    let id = |n: &str| page.items.iter().find(|a| a.file_name == n).unwrap().id;
    Setup {
        photo: id("exif-full-rot6.jpg"),
        twin: id("EXIF-FULL-ROT6.jpeg"),
        video: id("video-rot90.mp4"),
        app,
        library,
        media,
        out,
        _data: data,
    }
}

fn request(parent: &Path, items: &[AssetId], encoding: PhotoEncoding, sidecars: bool, gps: bool) -> PhotoExportRequest {
    PhotoExportRequest {
        parent: parent.to_str().unwrap().into(),
        items: items
            .iter()
            .map(|&asset| PhotoExportItem { asset, variant: None })
            .collect(),
        encoding,
        sidecars,
        include_gps: gps,
    }
}

#[tokio::test]
async fn edited_photos_are_exported_without_touching_originals() {
    if !tools_present() {
        return;
    }
    let s = setup().await;
    let app = &s.app;
    let before = snapshot(s.media.path());

    // The photo gets a rating, a tag and an edit (a quarter turn, black and white).
    let detail = app.get_asset(s.photo).await.unwrap();
    app.update_assets(
        s.library,
        vec![AssetVersion {
            id: s.photo,
            revision: detail.summary.revision,
        }],
        AssetChanges {
            rating: Some(4),
            add_tags: vec![TagPath::new("Places/Zurich").unwrap()],
            ..AssetChanges::default()
        },
    )
    .await
    .unwrap();
    let variant = app.create_edit_variant(s.photo, "Edit", None).await.unwrap();
    let mut recipe = EditRecipe::default();
    recipe.geometry.quarter_turns = 1;
    recipe.color.black_and_white = true;
    app.save_edit(variant.id, variant.revision, &recipe).await.unwrap();

    let encoding = PhotoEncoding {
        format: PhotoFormat::Jpeg,
        quality: 90,
        max_edge: Some(32),
        sixteen_bit: false,
    };
    let export = app
        .start_photo_export(
            s.library,
            request(s.out.path(), &[s.photo, s.twin, s.video], encoding, true, false),
        )
        .await
        .unwrap();
    assert_eq!(export.kind, ExportKind::Photos);
    let job = wait(app, export.job_id).await;
    assert_eq!(job.status, JobStatus::CompletedWithErrors, "{job:?}");
    assert_eq!((job.added, job.warning_count), (2, 1), "the video is skipped");
    let issues = app.job_issues(export.job_id, 10).await.unwrap();
    assert!(issues[0].message.contains("video"), "{issues:?}");

    let export = app.get_export(export.id).await.unwrap();
    assert_eq!(export.status, ExportStatus::Finished);
    assert!(export.folder.starts_with("imgstow-photos-Photos-"), "{}", export.folder);
    assert_eq!((export.assets, export.files), (2, 4));
    let dir = s.out.path().join(&export.folder);
    let mut names: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "EXIF-FULL-ROT6-2.jpg",
            "EXIF-FULL-ROT6-2.xmp",
            "exif-full-rot6.jpg",
            "exif-full-rot6.xmp"
        ],
        "unique names, a sidecar each"
    );
    assert_eq!(
        export.bytes,
        names
            .iter()
            .map(|n| fs::metadata(dir.join(n)).unwrap().len())
            .sum::<u64>()
    );

    // The edited photo: turned twice (orientation and recipe), grey, profile embedded.
    let edited = dir.join("exif-full-rot6.jpg");
    assert_eq!(
        (header(&edited, "width"), header(&edited, "height")),
        ("32".into(), "24".into())
    );
    assert!(!header(&edited, "icc-profile-data").is_empty());
    assert!(header(&edited, "exif-data").is_empty(), "no EXIF, so no GPS either");
    // The unedited twin keeps the displayed orientation.
    let plain = dir.join("EXIF-FULL-ROT6-2.jpg");
    assert_eq!(
        (header(&plain, "width"), header(&plain, "height")),
        ("24".into(), "32".into())
    );

    let xmp = fs::read_to_string(dir.join("exif-full-rot6.xmp")).unwrap();
    assert!(xmp.contains("xmp:Rating=\"4\""), "{xmp}");
    assert!(xmp.contains("<rdf:li>Zurich</rdf:li>"), "{xmp}");
    assert!(xmp.contains("<rdf:li>Places|Zurich</rdf:li>"), "{xmp}");
    assert!(
        xmp.contains("exif:DateTimeOriginal=\"2023-07-14T18:30:05+02:00\""),
        "{xmp}"
    );
    assert!(!xmp.contains("GPS"), "GPS only when asked for: {xmp}");

    // GPS on request, 16-bit TIFF at full size.
    let encoding = PhotoEncoding {
        format: PhotoFormat::Tiff,
        quality: 90,
        max_edge: None,
        sixteen_bit: true,
    };
    let export = app
        .start_photo_export(s.library, request(s.out.path(), &[s.photo], encoding, true, true))
        .await
        .unwrap();
    assert_eq!(wait(app, export.job_id).await.status, JobStatus::Succeeded);
    let export = app.get_export(export.id).await.unwrap();
    let dir = s.out.path().join(&export.folder);
    let tiff = dir.join("exif-full-rot6.tif");
    assert_eq!(
        (header(&tiff, "width"), header(&tiff, "height")),
        ("64".into(), "48".into())
    );
    assert!(header(&tiff, "format").contains("USHORT"));
    let xmp = fs::read_to_string(dir.join("exif-full-rot6.xmp")).unwrap();
    assert!(xmp.contains("exif:GPSLatitude=\"47,22.614000N\""), "{xmp}");
    assert!(xmp.contains("exif:GPSLongitude=\"8,32.502000E\""), "{xmp}");

    // Same files, same bytes, same times: nothing changed or added in the library folder.
    assert_eq!(snapshot(s.media.path()), before, "originals unchanged");
}

#[tokio::test]
async fn exports_refuse_library_folders_and_bad_settings() {
    if !tools_present() {
        return;
    }
    let s = setup().await;
    let encoding = PhotoEncoding {
        format: PhotoFormat::Png,
        quality: 90,
        max_edge: None,
        sixteen_bit: false,
    };
    let inside = s.media.path().join("sub");
    let err = s
        .app
        .start_photo_export(s.library, request(&inside, &[s.photo], encoding, false, false))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
    let webp16 = PhotoEncoding {
        format: PhotoFormat::Webp,
        sixteen_bit: true,
        ..encoding
    };
    let err = s
        .app
        .start_photo_export(s.library, request(s.out.path(), &[s.photo], webp16, false, false))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
    assert_eq!(fs::read_dir(s.out.path()).unwrap().count(), 0, "nothing was created");
}

/// ADR 0036: thumbnails and previews show the edit of the most recently changed
/// variant; `original` shows the original; undoing to the unedited picture
/// shows the original again. The summary's `edit` token follows every change.
#[tokio::test]
async fn thumbnails_and_previews_show_the_edit() {
    if !tools_present() {
        return;
    }
    let s = setup().await;
    let app = &s.app;
    let dims = |p: &Path| (header(p, "width"), header(p, "height"));
    let token = |app: &App, id: AssetId| {
        let app = app.clone();
        async move { app.get_asset(id).await.unwrap().summary.edit }
    };
    let plain = app.thumbnail(s.photo, false).await.unwrap();
    assert_eq!(
        dims(&plain),
        ("48".into(), "64".into()),
        "portrait, unedited, never enlarged"
    );
    assert_eq!(token(app, s.photo).await, None);

    let variant = app.create_edit_variant(s.photo, "Edit", None).await.unwrap();
    assert_eq!(token(app, s.photo).await, None, "an empty variant changes nothing");
    let mut recipe = EditRecipe::default();
    recipe.geometry.quarter_turns = 1;
    let saved = app.save_edit(variant.id, variant.revision, &recipe).await.unwrap();
    let first = token(app, s.photo).await.expect("edited");
    let edited = app.thumbnail(s.photo, false).await.unwrap();
    assert_ne!(edited, plain);
    assert_eq!(dims(&edited), ("64".into(), "48".into()), "turned");
    let preview = app.preview(s.photo, false).await.unwrap();
    assert_eq!(dims(&preview), ("64".into(), "48".into()), "never enlarged");
    assert_eq!(
        app.thumbnail(s.photo, true).await.unwrap(),
        plain,
        "original on request"
    );

    // A crop: decoded large enough that the kept part keeps its pixels.
    recipe.geometry.crop = Some(imgstow_domain::edit::CropRect {
        x: 0.0,
        y: 0.0,
        width: 0.5,
        height: 1.0,
    });
    let cropped = app.save_edit(saved.id, saved.revision, &recipe).await.unwrap();
    let second = token(app, s.photo).await.expect("edited");
    assert_ne!(first, second, "the token follows the edit");
    let thumb = app.thumbnail(s.photo, false).await.unwrap();
    assert_eq!(dims(&thumb), ("32".into(), "48".into()), "the left half of 64 x 48");

    // Undo twice: back to the unedited picture.
    let undone = app
        .step_edit(cropped.id, cropped.revision, imgstow_application::edit::EditStep::Undo)
        .await
        .unwrap();
    app.step_edit(undone.id, undone.revision, imgstow_application::edit::EditStep::Undo)
        .await
        .unwrap();
    assert_eq!(token(app, s.photo).await, None);
    assert_eq!(app.thumbnail(s.photo, false).await.unwrap(), plain);
}

#[tokio::test]
async fn presets_are_saved_shared_and_applied_to_many_photos() {
    if !tools_present() {
        return;
    }
    let s = setup().await;
    let app = &s.app;
    let before = snapshot(s.media.path());

    // Saving keeps the look and drops the geometry.
    let mut look = EditRecipe::default();
    look.color.black_and_white = true;
    look.light.exposure = 0.5;
    look.geometry.quarter_turns = 2;
    let preset = app.create_edit_preset("  Mono  ", &look).await.unwrap();
    assert_eq!(preset.name, "Mono");
    assert_eq!(preset.recipe.geometry, EditRecipe::default().geometry);
    assert!(matches!(
        app.create_edit_preset("MONO", &look).await,
        Err(AppError::Conflict(_))
    ));
    let mut bad = EditRecipe::default();
    bad.light.exposure = 9.0;
    assert!(matches!(
        app.create_edit_preset("Bad", &bad).await,
        Err(AppError::InvalidInput(_))
    ));

    // A file round trip: the import gets a free name.
    let file = app.export_edit_preset(preset.id).await.unwrap();
    assert_eq!(file.format, PRESET_FILE_FORMAT);
    let json = serde_json::to_string(&file).unwrap();
    let copy = app
        .import_edit_preset(&serde_json::from_str(&json).unwrap())
        .await
        .unwrap();
    assert_eq!(copy.name, "Mono 2");
    assert_eq!(copy.recipe, preset.recipe);
    let mut newer = file.clone();
    newer.version = 2;
    assert!(matches!(
        app.import_edit_preset(&newer).await,
        Err(AppError::InvalidInput(_))
    ));
    let renamed = app
        .update_edit_preset(
            copy.id,
            &PresetUpdate {
                revision: copy.revision,
                name: Some("Mono soft".into()),
                recipe: None,
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        app.delete_edit_preset(renamed.id, copy.revision).await,
        Err(AppError::Conflict(_))
    ));
    app.delete_edit_preset(renamed.id, renamed.revision).await.unwrap();
    assert_eq!(app.edit_presets().await.unwrap().len(), 1);

    // The twin already has a crop: it stays, the look is replaced.
    let mut cropped = EditRecipe::default();
    cropped.geometry.crop = Some(imgstow_domain::edit::CropRect {
        x: 0.0,
        y: 0.0,
        width: 0.5,
        height: 1.0,
    });
    cropped.light.contrast = 40.0;
    let twin_variant = app.create_edit_variant(s.twin, "Mine", Some(&cropped)).await.unwrap();

    let job = app
        .apply_edit_preset(
            s.library,
            preset.id,
            ApplyPresetRequest {
                assets: vec![s.photo, s.twin, s.video],
                variant_name: "Edit".into(),
            },
        )
        .await
        .unwrap();
    let done = wait(app, job.id).await;
    assert_eq!(done.status, JobStatus::CompletedWithErrors);
    assert_eq!((done.updated, done.unchanged, done.warning_count), (2, 0, 1));
    let issues = app.job_issues(job.id, 10).await.unwrap();
    assert!(issues[0].message.contains("video"), "{issues:?}");

    let photo = app.edit_variants(s.photo).await.unwrap();
    assert_eq!(photo.len(), 1);
    assert_eq!(photo[0].name, "Edit");
    assert_eq!(photo[0].recipe, preset.recipe);
    let twin = app.edit_variants(s.twin).await.unwrap();
    assert_eq!(twin.len(), 1);
    assert_eq!(twin[0].head, 2);
    assert_eq!(twin[0].recipe.geometry, cropped.geometry);
    assert!(twin[0].recipe.color.black_and_white);
    assert_eq!(twin[0].recipe.light.contrast, 0.0);
    // Each photo can be undone on its own.
    let undone = app
        .step_edit(twin[0].id, twin[0].revision, EditStep::Undo)
        .await
        .unwrap();
    assert_eq!(undone.recipe, cropped);
    assert_ne!(undone.revision, twin_variant.revision);
    // The grid shows the edit.
    let page = app
        .list_assets(s.library, TimelineFilter::default(), PageStart::Beginning, 50)
        .await
        .unwrap();
    assert!(page.items.iter().find(|a| a.id == s.photo).unwrap().edit.is_some());

    // Applying again changes nothing where the look is already there.
    let again = app
        .apply_edit_preset(
            s.library,
            preset.id,
            ApplyPresetRequest {
                assets: vec![s.photo],
                variant_name: "Edit".into(),
            },
        )
        .await
        .unwrap();
    let again = wait(app, again.id).await;
    assert_eq!(
        (again.status, again.updated, again.unchanged),
        (JobStatus::Succeeded, 0, 1)
    );
    assert!(matches!(
        app.apply_edit_preset(
            s.library,
            preset.id,
            ApplyPresetRequest {
                assets: vec![],
                variant_name: "Edit".into()
            }
        )
        .await,
        Err(AppError::InvalidInput(_))
    ));

    assert_eq!(snapshot(s.media.path()), before, "originals are never touched");
}

/// Mean and largest difference per sample of two pictures of the same size,
/// on 8-bit sRGB pixels.
fn difference(a: &Path, b: &Path) -> (f64, f64) {
    let dir = tempfile::tempdir().unwrap();
    let vips = |args: &[&std::ffi::OsStr]| {
        let out = Command::new("vips")
            .args(args)
            .env("VIPS_WARNING", "0")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let flat = |p: &Path, name: &str| {
        let out = dir.path().join(name);
        vips(&["colourspace".as_ref(), p.as_os_str(), out.as_os_str(), "srgb".as_ref()]);
        let cast = dir.path().join(format!("c{name}"));
        vips(&["cast".as_ref(), out.as_os_str(), cast.as_os_str(), "short".as_ref()]);
        cast
    };
    let (a, b) = (flat(a, "a.v"), flat(b, "b.v"));
    let diff = dir.path().join("d.v");
    vips(&["subtract".as_ref(), a.as_os_str(), b.as_os_str(), diff.as_os_str()]);
    let abs = dir.path().join("abs.v");
    vips(&["abs".as_ref(), diff.as_os_str(), abs.as_os_str()]);
    let mean: f64 = vips(&["avg".as_ref(), abs.as_os_str()]).parse().unwrap();
    let max: f64 = vips(&["max".as_ref(), abs.as_os_str()]).parse().unwrap();
    (mean, max)
}

/// M2 gate "preview/render" (ADR 0033): the viewer's preview and the export
/// come from the same pipeline, so an edited photo looks the same in both.
#[tokio::test]
async fn the_preview_shows_what_the_export_writes() {
    if !tools_present() {
        return;
    }
    let s = setup().await;
    let app = &s.app;
    let variant = app.create_edit_variant(s.photo, "Edit", None).await.unwrap();
    let mut recipe = EditRecipe::default();
    recipe.geometry.quarter_turns = 1;
    recipe.geometry.crop = Some(imgstow_domain::edit::CropRect {
        x: 0.1,
        y: 0.0,
        width: 0.8,
        height: 0.9,
    });
    recipe.light.exposure = 0.4;
    recipe.light.contrast = 30.0;
    recipe.color.saturation = 40.0;
    recipe.color.temperature = 15.0;
    recipe.detail.vignette = -30.0;
    app.save_edit(variant.id, variant.revision, &recipe).await.unwrap();

    let preview = app.preview(s.photo, false).await.unwrap();
    let encoding = PhotoEncoding {
        format: PhotoFormat::Png,
        quality: 90,
        max_edge: None,
        sixteen_bit: false,
    };
    let export = app
        .start_photo_export(s.library, request(s.out.path(), &[s.photo], encoding, false, false))
        .await
        .unwrap();
    assert_eq!(wait(app, export.job_id).await.status, JobStatus::Succeeded);
    let folder = s.out.path().join(app.get_export(export.id).await.unwrap().folder);
    let file = fs::read_dir(&folder).unwrap().next().unwrap().unwrap().path();

    let size = |p: &Path| (header(p, "width"), header(p, "height"));
    assert_eq!(
        size(&preview),
        size(&file),
        "the photo is smaller than a preview: both are full size"
    );
    // The preview is a JPEG of the render, the export a lossless PNG. Encoded
    // the way the preview is, the export must give the preview's pixels.
    let jpeg = s.out.path().join("export-as-preview.jpg");
    let status = Command::new("vips")
        .arg("copy")
        .arg(&file)
        // Quality of shown derivatives (`DERIVATIVE_QUALITY` in imgstow-media).
        .arg(format!("{}[Q=85,strip]", jpeg.display()))
        .env("VIPS_WARNING", "0")
        .status()
        .unwrap();
    assert!(status.success());
    let (mean, max) = difference(&preview, &jpeg);
    assert!(
        mean < 0.05 && max <= 2.0,
        "preview and export differ: mean {mean}, max {max}"
    );
    // And the export itself is close to the preview (JPEG noise only).
    let (mean, _) = difference(&preview, &file);
    assert!(mean < 2.0, "mean {mean}");
}
