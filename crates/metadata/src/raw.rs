//! Finds the EXIF data in camera RAW files (ADR 0076). Most RAW formats are
//! TIFF files; the others wrap TIFF or JPEG data in their own container. Only
//! headers are read here, and every size from the file is limited.

use std::io::{BufRead, Read, Seek, SeekFrom};

/// EXIF as it is stored in the file.
pub enum Block {
    /// The file itself is TIFF: DNG, CR2, NEF, ARW, plain TIFF; with an own
    /// magic number ORF and RW2.
    Tiff { own_magic: bool },
    /// The beginning of the camera's JPEG preview, which has the EXIF (RAF).
    Jpeg(Vec<u8>),
    /// The metadata boxes of a CR3: main directory, EXIF and GPS.
    Canon {
        main: Option<Vec<u8>>,
        exif: Option<Vec<u8>>,
        gps: Option<Vec<u8>>,
    },
}

/// EXIF in a JPEG lies in one of its first segments, each at most 64 KiB.
const JPEG_HEAD_BYTES: u64 = 1024 * 1024;
const MAX_CMT_BYTES: u64 = 1024 * 1024;
/// Boxes looked at on one level of a CR3.
const MAX_BOXES: usize = 64;
/// Canon's box of metadata inside `moov`.
const CANON_UUID: [u8; 16] = [
    0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48,
];

/// Looks at the beginning of the file. `None`: neither TIFF nor RAW.
pub fn locate<R: BufRead + Seek>(reader: &mut R) -> std::io::Result<Option<Block>> {
    reader.rewind()?;
    let mut head = Vec::new();
    reader.by_ref().take(92).read_to_end(&mut head)?;
    if head.starts_with(b"II\x2a\0") || head.starts_with(b"MM\0\x2a") {
        return Ok(Some(Block::Tiff { own_magic: false }));
    }
    if [b"IIRO", b"IIRS", b"MMOR", b"IIU\0"]
        .iter()
        .any(|m| head.starts_with(*m))
    {
        return Ok(Some(Block::Tiff { own_magic: true }));
    }
    if head.starts_with(b"FUJIFILMCCD-RAW") && head.len() == 92 {
        let field = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let (offset, length) = (field(84), field(88));
        reader.seek(SeekFrom::Start(offset.into()))?;
        let mut jpeg = Vec::new();
        reader
            .by_ref()
            .take(JPEG_HEAD_BYTES.min(length.into()))
            .read_to_end(&mut jpeg)?;
        return Ok(Some(Block::Jpeg(jpeg)));
    }
    if head.get(4..12) == Some(b"ftypcrx ") {
        return canon(reader).map(Some);
    }
    Ok(None)
}

/// Olympus and Panasonic use their own number in place of TIFF's 42.
pub fn restore_tiff_magic(bytes: &mut [u8]) {
    match bytes {
        [b'M', b'M', a, b, ..] => (*a, *b) = (0, 0x2a),
        [_, _, a, b, ..] => (*a, *b) = (0x2a, 0),
        _ => {}
    }
}

fn canon<R: BufRead + Seek>(reader: &mut R) -> std::io::Result<Block> {
    let (mut main, mut exif, mut gps) = (None, None, None);
    let end = reader.seek(SeekFrom::End(0))?;
    if let Some((start, end)) = find_box(reader, 0, end, |kind, _| kind == b"moov")?
        && let Some((start, end)) = find_box(reader, start, end, |kind, id| kind == b"uuid" && id == CANON_UUID)?
    {
        // The box starts with its id.
        for (kind, target) in [(b"CMT1", &mut main), (b"CMT2", &mut exif), (b"CMT4", &mut gps)] {
            if let Some((from, to)) = find_box(reader, start + 16, end, |k, _| k == kind)? {
                reader.seek(SeekFrom::Start(from))?;
                let mut bytes = Vec::new();
                reader
                    .by_ref()
                    .take((to - from).min(MAX_CMT_BYTES))
                    .read_to_end(&mut bytes)?;
                *target = Some(bytes);
            }
        }
    }
    Ok(Block::Canon { main, exif, gps })
}

/// Start and end of the content of the first matching box between `start` and
/// `end`. `wanted` gets the type and the first 16 bytes of the content.
fn find_box<R: BufRead + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    wanted: impl Fn(&[u8], [u8; 16]) -> bool,
) -> std::io::Result<Option<(u64, u64)>> {
    let mut at = start;
    for _ in 0..MAX_BOXES {
        if at.saturating_add(8) > end {
            break;
        }
        reader.seek(SeekFrom::Start(at))?;
        let mut head = [0; 32];
        let mut filled = 0;
        while filled < head.len() {
            match reader.read(&mut head[filled..])? {
                0 => break,
                n => filled += n,
            }
        }
        let size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        let (header, size) = match size {
            0 => (8, end - at),
            1 => {
                let mut large = [0; 8];
                large.copy_from_slice(&head[8..16]);
                (16, u64::from_be_bytes(large))
            }
            n => (8, n),
        };
        let Some(next) = at.checked_add(size).filter(|next| size >= header && *next <= end) else {
            break;
        };
        let mut id = [0; 16];
        let content = header as usize;
        id.copy_from_slice(&head[content..content + 16]);
        if wanted(&head[4..8], id) {
            return Ok(Some((at + header, next)));
        }
        at = next;
    }
    Ok(None)
}
