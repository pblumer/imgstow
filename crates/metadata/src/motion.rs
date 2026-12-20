//! Motion Photos (MED-01.3, ADR 0045): a JPEG with a short MP4 appended and
//! announced in its XMP, as written by Android cameras. Two announcements are
//! read: Motion Photo 1.0 (`GCamera:MotionPhoto` with a `Container:Directory`
//! whose `MotionPhoto` item gives the video's length) and the older
//! MicroVideo (`GCamera:MicroVideo` with `GCamera:MicroVideoOffset`, the
//! video's length counted from the end of the file). The video is only
//! believed when an MP4 `ftyp` box starts exactly there; nothing is decoded.

use crate::descriptive::{MAX_BLOCK_BYTES, embedded_blocks};
use imgstow_domain::MediaFormat;
use quick_xml::NsReader;
use quick_xml::XmlVersion;
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const NS_CAMERA: &str = "http://ns.google.com/photos/1.0/camera/";
const NS_CONTAINER: &str = "http://ns.google.com/photos/1.0/container/";
const NS_ITEM: &str = "http://ns.google.com/photos/1.0/container/item/";
/// Smallest embedded video believed (an `ftyp` box and a little more).
const MIN_VIDEO_BYTES: u64 = 64;

/// Length in bytes of the video at the end of a Motion Photo, after checking
/// that an MP4 starts there; `None` for any other file.
pub fn motion_video_bytes(path: &Path, format: MediaFormat) -> Option<u64> {
    if format != MediaFormat::Jpeg {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let xmp = embedded_blocks(&mut file, format).ok()?.xmp?;
    let length = announced_video_bytes(&xmp)?;
    let size = file.metadata().ok()?.len();
    if length < MIN_VIDEO_BYTES || length >= size {
        return None;
    }
    file.seek(SeekFrom::Start(size - length)).ok()?;
    let mut head = [0u8; 8];
    file.read_exact(&mut head).ok()?;
    (&head[4..8] == b"ftyp").then_some(length)
}

/// The video length an XMP packet announces, if it announces a Motion Photo.
pub fn announced_video_bytes(xmp: &[u8]) -> Option<u64> {
    if xmp.len() > MAX_BLOCK_BYTES {
        return None;
    }
    let text = std::str::from_utf8(xmp).ok()?.trim_start_matches('\u{feff}');
    let mut reader = NsReader::from_str(text);
    let mut flagged = false;
    let mut directory_length = None;
    let mut micro_offset = None;
    // A property written as an element: its local name until it closes.
    let mut open: Option<String> = None;
    loop {
        let (resolved, event) = reader.read_resolved_event().ok()?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let ns = namespace(&resolved).to_owned();
                let local = e.local_name().as_ref().to_owned();
                let mut semantic = None;
                let mut length = None;
                for attr in e.attributes().flatten() {
                    let (attr_ns, attr_local) = reader.resolver().resolve_attribute(attr.key);
                    let Ok(value) = attr.normalized_value(XmlVersion::Implicit1_0) else {
                        continue;
                    };
                    match (namespace(&attr_ns), attr_local.as_ref()) {
                        (NS_CAMERA, "MotionPhoto" | "MicroVideo") => flagged |= value.trim() == "1",
                        (NS_CAMERA, "MicroVideoOffset") => micro_offset = value.trim().parse().ok(),
                        (NS_ITEM, "Semantic") => semantic = Some(value.into_owned()),
                        (NS_ITEM, "Length") => length = value.trim().parse::<u64>().ok(),
                        _ => {}
                    }
                }
                if ns == NS_CONTAINER && local == "Item" && semantic.as_deref() == Some("MotionPhoto") {
                    directory_length = length;
                }
                if ns == NS_CAMERA && matches!(event, Event::Start(_)) {
                    open = Some(local);
                }
            }
            Event::Text(ref t) => {
                if let Some(local) = open.as_deref() {
                    let value = t.xml10_content();
                    match local {
                        "MotionPhoto" | "MicroVideo" => flagged |= value.trim() == "1",
                        "MicroVideoOffset" => micro_offset = value.trim().parse().ok(),
                        _ => {}
                    }
                }
            }
            Event::End(_) => open = None,
            Event::Eof => break,
            _ => {}
        }
    }
    if !flagged {
        return None;
    }
    directory_length.or(micro_offset).filter(|n| *n > 0)
}

fn namespace<'a>(resolved: &'a ResolveResult<'a>) -> &'a str {
    match resolved {
        ResolveResult::Bound(ns) => ns.0,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(description: &str) -> String {
        format!(
            "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
             {description}</rdf:RDF></x:xmpmeta>"
        )
    }

    #[test]
    fn motion_photo_announcements_are_read() {
        let directory = packet(&format!(
            "<rdf:Description xmlns:GCamera='{NS_CAMERA}' xmlns:Container='{NS_CONTAINER}' xmlns:Item='{NS_ITEM}' \
             GCamera:MotionPhoto='1'><Container:Directory><rdf:Seq>\
             <rdf:li rdf:parseType='Resource'><Container:Item Item:Semantic='Primary' Item:Length='0'/></rdf:li>\
             <rdf:li rdf:parseType='Resource'><Container:Item Item:Semantic='MotionPhoto' Item:Length='3071'/></rdf:li>\
             </rdf:Seq></Container:Directory></rdf:Description>"
        ));
        assert_eq!(announced_video_bytes(directory.as_bytes()), Some(3071));
        let micro = packet(&format!(
            "<rdf:Description xmlns:GCamera='{NS_CAMERA}' GCamera:MicroVideo='1' GCamera:MicroVideoOffset='5000'/>"
        ));
        assert_eq!(announced_video_bytes(micro.as_bytes()), Some(5000));
        let elements = packet(&format!(
            "<rdf:Description xmlns:GCamera='{NS_CAMERA}'><GCamera:MicroVideo>1</GCamera:MicroVideo>\
             <GCamera:MicroVideoOffset>777</GCamera:MicroVideoOffset></rdf:Description>"
        ));
        assert_eq!(announced_video_bytes(elements.as_bytes()), Some(777));
        // Announced as off, or no length: not a Motion Photo.
        let off = packet(&format!(
            "<rdf:Description xmlns:GCamera='{NS_CAMERA}' GCamera:MicroVideo='0' GCamera:MicroVideoOffset='5000'/>"
        ));
        assert_eq!(announced_video_bytes(off.as_bytes()), None);
        let no_length = packet(&format!(
            "<rdf:Description xmlns:GCamera='{NS_CAMERA}' GCamera:MotionPhoto='1'/>"
        ));
        assert_eq!(announced_video_bytes(no_length.as_bytes()), None);
        assert_eq!(announced_video_bytes(b"<not xml"), None);
    }

    #[test]
    fn the_video_must_start_where_announced() {
        let dir = tempfile::tempdir().unwrap();
        let xmp = packet(&format!(
            "<rdf:Description xmlns:GCamera='{NS_CAMERA}' GCamera:MicroVideo='1' GCamera:MicroVideoOffset='100'/>"
        ));
        let payload = [b"http://ns.adobe.com/xap/1.0/\0".as_slice(), xmp.as_bytes()].concat();
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend_from_slice(&u16::try_from(payload.len() + 2).unwrap().to_be_bytes());
        jpeg.extend_from_slice(&payload);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        let mut video = vec![0, 0, 0, 24];
        video.extend_from_slice(b"ftypisom");
        video.resize(100, 0);
        let good = dir.path().join("good.jpg");
        std::fs::write(&good, [jpeg.as_slice(), &video].concat()).unwrap();
        assert_eq!(motion_video_bytes(&good, MediaFormat::Jpeg), Some(100));
        assert_eq!(motion_video_bytes(&good, MediaFormat::Png), None);
        // One byte off: no MP4 there.
        let shifted = dir.path().join("shifted.jpg");
        std::fs::write(&shifted, [jpeg.as_slice(), &video, &[0]].concat()).unwrap();
        assert_eq!(motion_video_bytes(&shifted, MediaFormat::Jpeg), None);
        // Announced but cut off.
        let short = dir.path().join("short.jpg");
        std::fs::write(&short, &jpeg).unwrap();
        assert_eq!(motion_video_bytes(&short, MediaFormat::Jpeg), None);
    }
}
