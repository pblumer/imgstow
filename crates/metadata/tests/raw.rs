//! EXIF of camera RAW files (ADR 0076). The containers are built here around
//! the EXIF block of a fixture; `real_cameras` reads real files, which are not
//! in the repository (`scripts/fetch-raw-samples.sh`).

use imgstow_application::ports::MetadataReader;
use imgstow_domain::MediaFormat;
use imgstow_metadata::exif::{ExifData, read_from};
use imgstow_metadata::{MediaMetadataReader, MetadataTools};
use proptest::prelude::*;
use std::io::Cursor;
use std::path::{Path, PathBuf};

fn jpeg() -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media/exif-full-rot6.jpg")).unwrap()
}

/// The TIFF block inside the EXIF segment of the JPEG.
fn tiff() -> Vec<u8> {
    let jpeg = jpeg();
    let at = jpeg.windows(6).position(|w| w == b"Exif\0\0").unwrap();
    let length = usize::from(u16::from_be_bytes([jpeg[at - 2], jpeg[at - 1]]));
    jpeg[at + 6..at - 2 + length].to_vec()
}

/// ORF and RW2 are little-endian TIFF with their own magic number.
fn with_magic(magic: &[u8; 2]) -> Vec<u8> {
    let mut main = main_fields();
    main.extend([(0x8769, 4, 1, vec![0; 4]), (0x8825, 4, 1, vec![0; 4])]);
    let exif_at = 8 + directory(8, &main).len() as u32;
    let exif = directory(exif_at, &exif_fields());
    let gps_at = exif_at + exif.len() as u32;
    main[3].3 = exif_at.to_le_bytes().to_vec();
    main[4].3 = gps_at.to_le_bytes().to_vec();
    [
        b"II".to_vec(),
        magic.to_vec(),
        8_u32.to_le_bytes().to_vec(),
        directory(8, &main),
        exif,
        directory(gps_at, &gps_fields()),
    ]
    .concat()
}

fn raf() -> Vec<u8> {
    let jpeg = jpeg();
    let mut bytes = b"FUJIFILMCCD-RAW 0201FF000000TestCam 1".to_vec();
    bytes.resize(84, 0);
    bytes.extend(148_u32.to_be_bytes());
    bytes.extend((jpeg.len() as u32).to_be_bytes());
    bytes.resize(148, 0);
    bytes.extend(jpeg);
    bytes.extend([0; 64]);
    bytes
}

fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut bytes = (content.len() as u32 + 8).to_be_bytes().to_vec();
    bytes.extend(kind);
    bytes.extend(content);
    bytes
}

type Field = (u16, u16, u32, Vec<u8>);

/// A little-endian TIFF directory at the offset `at`, of `(tag, type, count,
/// value)`; values of more than four bytes are placed behind it.
fn directory(at: u32, fields: &[Field]) -> Vec<u8> {
    let mut bytes = (fields.len() as u16).to_le_bytes().to_vec();
    let mut behind: Vec<u8> = Vec::new();
    let start = at as usize + 2 + fields.len() * 12 + 4;
    for (tag, kind, count, value) in fields {
        bytes.extend(tag.to_le_bytes());
        bytes.extend(kind.to_le_bytes());
        bytes.extend(count.to_le_bytes());
        if value.len() <= 4 {
            let mut inline = value.clone();
            inline.resize(4, 0);
            bytes.extend(inline);
        } else {
            bytes.extend(((start + behind.len()) as u32).to_le_bytes());
            behind.extend(value);
        }
    }
    bytes.extend([0; 4]);
    bytes.extend(behind);
    bytes
}

fn text(tag: u16, value: &str) -> Field {
    (tag, 2, value.len() as u32 + 1, [value.as_bytes(), &[0]].concat())
}

fn main_fields() -> Vec<Field> {
    vec![
        text(0x010f, "TestMaker"),
        text(0x0110, "TestCam 1"),
        (0x0112, 3, 1, vec![6, 0]),
    ]
}

fn exif_fields() -> Vec<Field> {
    vec![
        text(0x9003, "2023:07:14 18:30:05"),
        text(0x9011, "+02:00"),
        text(0xa434, "TestLens 50mm"),
    ]
}

fn gps_fields() -> Vec<Field> {
    vec![
        text(1, "N"),
        (2, 5, 3, rationals([470_000, 220_000, 368_400])),
        text(3, "E"),
        (4, 5, 3, rationals([80_000, 325_000, 1_200])),
    ]
}

fn rationals(values: [u32; 3]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| [v.to_le_bytes(), 10_000_u32.to_le_bytes()].concat())
        .collect()
}

fn cr3() -> Vec<u8> {
    let block = |fields: Vec<Field>| [b"II\x2a\0\x08\0\0\0".to_vec(), directory(8, &fields)].concat();
    let canon = [
        vec![
            0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48,
        ],
        boxed(b"CNCV", b"CanonCR3_001/00.09.00/00.00.00"),
        boxed(b"CMT1", &block(main_fields())),
        boxed(b"CMT2", &block(exif_fields())),
        boxed(b"CMT4", &block(gps_fields())),
    ]
    .concat();
    [
        boxed(b"ftyp", b"crx \0\0\0\x01crx isom"),
        boxed(b"moov", &boxed(b"uuid", &canon)),
        boxed(b"mdat", &[0; 32]),
    ]
    .concat()
}

/// A TIFF whose directory lies behind the part that is read first.
fn directory_at_the_end() -> Vec<u8> {
    const SHIFT: u32 = 5 * 1024 * 1024;
    let text = b"TestCam 1\0";
    let mut bytes = b"II\x2a\0".to_vec();
    bytes.extend(SHIFT.to_le_bytes());
    bytes.resize(SHIFT as usize, 0);
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(0x0110_u16.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend((SHIFT + 18).to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(text);
    bytes
}

fn read(bytes: &[u8]) -> ExifData {
    read_from(Cursor::new(bytes)).unwrap().unwrap()
}

#[test]
fn every_raw_container_gives_time_camera_and_place() {
    for (name, bytes) in [
        ("DNG, CR2, NEF, ARW", tiff()),
        ("ORF", with_magic(b"RO")),
        ("ORF of old cameras", with_magic(b"RS")),
        ("RW2", with_magic(b"U\0")),
        ("RAF", raf()),
        ("CR3", cr3()),
    ] {
        let data = read(&bytes);
        assert!(data.warnings.is_empty(), "{name}: {:?}", data.warnings);
        let time = data.capture_time.unwrap_or_else(|| panic!("{name}: no capture time"));
        assert_eq!(time.local_string(), "2023-07-14T18:30:05", "{name}");
        assert_eq!(time.offset_string().as_deref(), Some("+02:00"), "{name}");
        assert_eq!(data.camera_make.as_deref(), Some("TestMaker"), "{name}");
        assert_eq!(data.camera_model.as_deref(), Some("TestCam 1"), "{name}");
        assert_eq!(data.lens_model.as_deref(), Some("TestLens 50mm"), "{name}");
        assert_eq!(data.orientation, Some(6), "{name}");
        let (lat, lon) = data.gps.unwrap_or_else(|| panic!("{name}: no position"));
        assert!(
            (lat - 47.3769).abs() < 1e-4 && (lon - 8.5417).abs() < 1e-4,
            "{name}: {lat} {lon}"
        );
    }
}

#[test]
fn tags_behind_the_pixels_are_found() {
    let data = read(&directory_at_the_end());
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    assert_eq!(data.camera_model.as_deref(), Some("TestCam 1"));
}

/// A real file per format with what exiftool says about it. `IMGSTOW_RAW_SAMPLES`
/// is the folder filled by `scripts/fetch-raw-samples.sh`.
#[tokio::test]
async fn real_cameras() {
    let Some(dir) = std::env::var_os("IMGSTOW_RAW_SAMPLES").map(PathBuf::from) else {
        eprintln!("skipped: IMGSTOW_RAW_SAMPLES is not set");
        return;
    };
    let reader = MediaMetadataReader::new(MetadataTools::discover(None));
    for (name, time, model, lens) in [
        ("canon_350d.cr2", "2008-05-23T14:51:02", "Canon EOS 350D DIGITAL", None),
        ("canon_eosr_craw.cr3", "2021-05-11T09:32:38", "Canon EOS R", None),
        ("fuji_xt1.raf", "2017-12-29T11:09:16", "X-T1", Some("XF23mmF1.4 R")),
        (
            "iphone12pro.dng",
            "2020-12-29T14:24:45",
            "iPhone 12 Pro",
            Some("iPhone 12 Pro back triple camera 4.2mm f/1.6"),
        ),
        ("nikon_d40.nef", "2019-12-25T11:50:21", "NIKON D40", None),
        ("olympus_c5050z.orf", "2005-05-29T11:50:06", "C5050Z", None),
        ("panasonic_gf1.rw2", "2016-06-05T13:35:13", "DMC-GF1", None),
        (
            "sony_nex3.arw",
            "2011-09-06T17:29:03",
            "NEX-3",
            Some("E 18-55mm F3.5-5.6 OSS"),
        ),
    ] {
        let format = MediaFormat::from_file_name(name).unwrap();
        let data = reader.read(&dir.join(name), format).await.unwrap();
        eprintln!(
            "{name}: {:?} {:?} {:?}",
            data.capture_time, data.camera_model, data.warnings
        );
        let read = data.capture_time.map(|t| t.local_string());
        assert_eq!(read.as_deref(), Some(time), "{name}");
        assert_eq!(data.camera_model.as_deref(), Some(model), "{name}");
        assert_eq!(data.lens_model.as_deref(), lens, "{name}");
    }
}

proptest! {
    #[test]
    fn damaged_raw_files_never_panic(
        kind in 0..5_usize,
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..24),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let mut bytes = [tiff, || with_magic(b"RO"), || with_magic(b"U\0"), raf, cr3][kind]();
        for (at, value) in changes {
            let at = at.index(bytes.len());
            bytes[at] = value;
        }
        if let Some(cut) = cut {
            bytes.truncate(cut.index(bytes.len()));
        }
        let _ = read_from(Cursor::new(&bytes));
    }
}
