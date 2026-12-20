//! Descriptive metadata from XMP and IPTC-IIM (LIB-04.1, ADR 0021): title,
//! description, creator, copyright, keywords and rating.
//!
//! Sources, by precedence (each field separately): an XMP sidecar next to the
//! file, XMP embedded in the file, IPTC-IIM embedded in the file. Embedded blocks
//! are found by walking the container structure of JPEG (APP1/APP13), PNG (iTXt)
//! and WebP (RIFF `XMP `) without decoding pixels. Every block and every value is
//! size-limited. The XML parser does not process DTDs: unknown entities are
//! dropped, nothing is loaded from outside the packet.

use imgstow_application::model::DescriptiveMetadata;
use imgstow_domain::MediaFormat;
use quick_xml::NsReader;
use quick_xml::XmlVersion;
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Largest XMP packet or IPTC block that is read.
pub const MAX_BLOCK_BYTES: usize = 1 << 20;
/// Longest title, creator or copyright, in characters.
const MAX_SHORT: usize = 500;
/// Longest description, in characters.
const MAX_LONG: usize = 4000;
/// At most this many keywords of at most `MAX_KEYWORD` characters.
const MAX_KEYWORDS: usize = 200;
const MAX_KEYWORD: usize = 200;
/// Deepest XML nesting accepted in an XMP packet.
const MAX_DEPTH: usize = 64;
/// Most container segments or chunks inspected per file.
const MAX_SEGMENTS: usize = 10_000;

const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
const NS_XMP: &str = "http://ns.adobe.com/xap/1.0/";
const NS_LR: &str = "http://ns.adobe.com/lightroom/1.0/";
const NS_XML: &str = "http://www.w3.org/XML/1998/namespace";
const NS_EXIF: &str = "http://ns.adobe.com/exif/1.0/";
const NS_PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";

/// Raw metadata blocks embedded in a file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Blocks {
    pub xmp: Option<Vec<u8>>,
    pub iptc: Option<Vec<u8>>,
}

/// Descriptive metadata embedded in `path` (XMP over IPTC-IIM), with warnings
/// for blocks that were found but could not be read.
pub fn read_embedded(path: &Path, format: MediaFormat) -> (DescriptiveMetadata, Vec<String>) {
    let mut warnings = Vec::new();
    let blocks = match std::fs::File::open(path).and_then(|mut file| embedded_blocks(&mut file, format)) {
        Ok(blocks) => blocks,
        Err(err) => {
            warnings.push(format!("embedded XMP/IPTC could not be read: {err}"));
            return (DescriptiveMetadata::default(), warnings);
        }
    };
    let iptc = blocks.iptc.as_deref().map(parse_iptc).unwrap_or_default();
    let xmp = match blocks.xmp.as_deref().map(parse_xmp) {
        Some(Ok(xmp)) => xmp,
        Some(Err(err)) => {
            warnings.push(format!("embedded XMP is not valid: {err}"));
            DescriptiveMetadata::default()
        }
        None => DescriptiveMetadata::default(),
    };
    let mut descriptive = iptc.overlay(xmp);
    // Time and place come from EXIF in files; XMP is used for them only in sidecars.
    descriptive.taken = None;
    descriptive.position = None;
    (descriptive, warnings)
}

/// Finds the XMP packet and IPTC-IIM block of a JPEG, PNG or WebP file.
pub fn embedded_blocks<R: Read + Seek>(reader: &mut R, format: MediaFormat) -> std::io::Result<Blocks> {
    match format {
        MediaFormat::Jpeg => jpeg_blocks(reader),
        MediaFormat::Png => png_blocks(reader),
        MediaFormat::Webp => webp_blocks(reader),
        _ => Ok(Blocks::default()),
    }
}

fn read_exact_vec<R: Read>(reader: &mut R, len: usize) -> std::io::Result<Vec<u8>> {
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(buf)
}

fn jpeg_blocks<R: Read + Seek>(r: &mut R) -> std::io::Result<Blocks> {
    const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
    const PHOTOSHOP_HEADER: &[u8] = b"Photoshop 3.0\0";
    let mut blocks = Blocks::default();
    let mut soi = [0u8; 2];
    r.read_exact(&mut soi)?;
    if soi != [0xFF, 0xD8] {
        return Ok(blocks);
    }
    for _ in 0..MAX_SEGMENTS {
        let mut byte = [0u8; 1];
        r.read_exact(&mut byte)?;
        if byte[0] != 0xFF {
            break; // not a marker: corrupt or unexpected data, stop quietly
        }
        let mut marker = 0xFF;
        while marker == 0xFF {
            r.read_exact(&mut byte)?;
            marker = byte[0];
        }
        match marker {
            0xD9 | 0xDA => break,           // end of image, start of scan
            0x01 | 0xD0..=0xD7 => continue, // markers without a length
            _ => {}
        }
        let mut len = [0u8; 2];
        r.read_exact(&mut len)?;
        let len = usize::from(u16::from_be_bytes(len));
        if len < 2 {
            break;
        }
        let payload = len - 2;
        match marker {
            0xE1 if blocks.xmp.is_none() => {
                let data = read_exact_vec(r, payload)?;
                if let Some(xmp) = data.strip_prefix(XMP_HEADER) {
                    blocks.xmp = Some(xmp.to_vec());
                }
            }
            0xED if blocks.iptc.is_none() => {
                let data = read_exact_vec(r, payload)?;
                if let Some(resources) = data.strip_prefix(PHOTOSHOP_HEADER) {
                    blocks.iptc = photoshop_iptc(resources);
                }
            }
            _ => {
                r.seek(SeekFrom::Current(payload as i64))?;
            }
        }
    }
    Ok(blocks)
}

/// The IPTC-IIM block (resource 0x0404) of Photoshop image resources.
fn photoshop_iptc(mut data: &[u8]) -> Option<Vec<u8>> {
    while data.len() >= 12 && data.starts_with(b"8BIM") {
        let id = u16::from_be_bytes([data[4], data[5]]);
        // Pascal string name, padded so that length byte + name is even.
        let name_len = usize::from(data[6]);
        let mut pos = 6 + 1 + name_len;
        if pos % 2 == 1 {
            pos += 1;
        }
        let size_bytes = data.get(pos..pos + 4)?;
        let size = u32::from_be_bytes(size_bytes.try_into().ok()?) as usize;
        pos += 4;
        let body = data.get(pos..pos.checked_add(size)?)?;
        if id == 0x0404 {
            return (body.len() <= MAX_BLOCK_BYTES).then(|| body.to_vec());
        }
        pos += size + size % 2;
        data = data.get(pos..)?;
    }
    None
}

fn png_blocks<R: Read + Seek>(r: &mut R) -> std::io::Result<Blocks> {
    let mut blocks = Blocks::default();
    let mut signature = [0u8; 8];
    r.read_exact(&mut signature)?;
    if signature != *b"\x89PNG\r\n\x1a\n" {
        return Ok(blocks);
    }
    for _ in 0..MAX_SEGMENTS {
        let mut head = [0u8; 8];
        if r.read_exact(&mut head).is_err() {
            break;
        }
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let kind = &head[4..8];
        if kind == b"IEND" {
            break;
        }
        if kind == b"iTXt" && blocks.xmp.is_none() && len <= MAX_BLOCK_BYTES {
            let data = read_exact_vec(r, len)?;
            blocks.xmp = png_itxt_xmp(&data);
            r.seek(SeekFrom::Current(4))?; // CRC
        } else {
            r.seek(SeekFrom::Current(len as i64 + 4))?;
        }
    }
    Ok(blocks)
}

/// The text of an uncompressed iTXt chunk with the XMP keyword.
fn png_itxt_xmp(data: &[u8]) -> Option<Vec<u8>> {
    let rest = data.strip_prefix(b"XML:com.adobe.xmp\0")?;
    let (&compressed, rest) = rest.split_first()?;
    if compressed != 0 {
        return None; // compressed XMP is rare; it would need a zlib decoder
    }
    let rest = rest.get(1..)?; // compression method
    let language_end = rest.iter().position(|b| *b == 0)?;
    let rest = &rest[language_end + 1..];
    let translated_end = rest.iter().position(|b| *b == 0)?;
    Some(rest[translated_end + 1..].to_vec())
}

fn webp_blocks<R: Read + Seek>(r: &mut R) -> std::io::Result<Blocks> {
    let mut blocks = Blocks::default();
    let mut head = [0u8; 12];
    r.read_exact(&mut head)?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WEBP" {
        return Ok(blocks);
    }
    for _ in 0..MAX_SEGMENTS {
        let mut chunk = [0u8; 8];
        if r.read_exact(&mut chunk).is_err() {
            break;
        }
        let len = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
        let padded = len + len % 2;
        if &chunk[0..4] == b"XMP " && len <= MAX_BLOCK_BYTES {
            blocks.xmp = Some(read_exact_vec(r, len)?);
            break;
        }
        r.seek(SeekFrom::Current(padded as i64))?;
    }
    Ok(blocks)
}

/// Trims, replaces control characters and limits the length; `None` when empty.
fn clean(value: &str, max_chars: usize) -> Option<String> {
    let text: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .chars()
        .take(max_chars)
        .collect();
    let text = text.trim_end().to_owned();
    (!text.is_empty()).then_some(text)
}

fn add_keyword(keywords: &mut Vec<String>, value: &str) {
    if keywords.len() >= MAX_KEYWORDS {
        return;
    }
    if let Some(k) = clean(value, MAX_KEYWORD)
        && !keywords.contains(&k)
    {
        keywords.push(k);
    }
}

/// XMP ratings are reals; -1 means rejected. Anything else is ignored.
fn parse_rating(value: &str) -> Option<i8> {
    let rating: f64 = value.trim().parse().ok()?;
    if !rating.is_finite() || !(-1.0..=5.0).contains(&rating) {
        return None;
    }
    Some(rating.round() as i8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Property {
    Title,
    Description,
    Rights,
    Creator,
    Subject,
    Hierarchical,
    Rating,
    Taken,
    Latitude,
    Longitude,
}

fn property(ns: &str, local: &str) -> Option<Property> {
    match (ns, local) {
        (NS_DC, "title") => Some(Property::Title),
        (NS_DC, "description") => Some(Property::Description),
        (NS_DC, "rights") => Some(Property::Rights),
        (NS_DC, "creator") => Some(Property::Creator),
        (NS_DC, "subject") => Some(Property::Subject),
        (NS_LR, "hierarchicalSubject") => Some(Property::Hierarchical),
        (NS_XMP, "Rating") => Some(Property::Rating),
        (NS_EXIF, "DateTimeOriginal") | (NS_PHOTOSHOP, "DateCreated") => Some(Property::Taken),
        (NS_EXIF, "GPSLatitude") => Some(Property::Latitude),
        (NS_EXIF, "GPSLongitude") => Some(Property::Longitude),
        _ => None,
    }
}

/// Collects one property value: a simple text or the items of an rdf:Alt,
/// rdf:Bag or rdf:Seq (with their language for alternatives).
struct Open {
    property: Property,
    depth: usize,
    text: String,
    items: Vec<(Option<String>, String)>,
    item: Option<(Option<String>, String)>,
}

fn apply(out: &mut DescriptiveMetadata, open: Open) {
    let Open {
        property, text, items, ..
    } = open;
    // An alternative: the x-default entry, else the first.
    let alternative = || {
        items
            .iter()
            .find(|(lang, _)| lang.as_deref() == Some("x-default"))
            .or_else(|| items.first())
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| text.clone())
    };
    match property {
        Property::Title => out.title = clean(&alternative(), MAX_SHORT),
        Property::Description => out.description = clean(&alternative(), MAX_LONG),
        Property::Rights => out.copyright = clean(&alternative(), MAX_SHORT),
        Property::Creator => {
            let names: Vec<String> = if items.is_empty() {
                vec![text.clone()]
            } else {
                items.iter().map(|(_, v)| v.clone()).collect()
            };
            let names: Vec<String> = names.iter().filter_map(|n| clean(n, MAX_SHORT)).collect();
            out.creator = clean(&names.join("; "), MAX_SHORT);
        }
        Property::Subject => {
            for (_, value) in &items {
                add_keyword(&mut out.keywords, value);
            }
        }
        Property::Hierarchical => {
            for (_, value) in &items {
                let path: Vec<&str> = value.split('|').map(str::trim).filter(|p| !p.is_empty()).collect();
                add_keyword(&mut out.keywords, &path.join("/"));
            }
        }
        Property::Rating => out.rating = parse_rating(&text),
        Property::Taken => {
            if out.taken.is_none() {
                out.taken = imgstow_domain::CaptureTime::from_xmp(&text, imgstow_domain::CaptureTimeSource::XmpSidecar);
            }
        }
        Property::Latitude | Property::Longitude => {
            let latitude = matches!(property, Property::Latitude);
            let Some(value) = parse_gps(&text, latitude) else {
                return;
            };
            // Kept in halves until both are there.
            let (lat, lon) = out.position.unwrap_or((f64::NAN, f64::NAN));
            out.position = Some(if latitude { (value, lon) } else { (lat, value) });
        }
    }
}

/// An XMP GPS coordinate: `DDD,MM.mmk` or `DDD,MM,SSk` with `k` one of
/// `N S E W`, or a plain decimal number.
fn parse_gps(text: &str, latitude: bool) -> Option<f64> {
    let text = text.trim();
    if text.len() > 40 {
        return None;
    }
    let value = if let Some(reference) = text.chars().last().filter(char::is_ascii_alphabetic) {
        let negative = match (reference.to_ascii_uppercase(), latitude) {
            ('N', true) | ('E', false) => false,
            ('S', true) | ('W', false) => true,
            _ => return None,
        };
        let parts: Vec<f64> = text[..text.len() - 1]
            .split(',')
            .map(|p| p.trim().parse::<f64>())
            .collect::<Result<_, _>>()
            .ok()?;
        let degrees = match parts.as_slice() {
            [d, m] => d + m / 60.0,
            [d, m, s] => d + m / 60.0 + s / 3600.0,
            _ => return None,
        };
        if negative { -degrees } else { degrees }
    } else {
        text.parse::<f64>().ok()?
    };
    let limit = if latitude { 90.0 } else { 180.0 };
    (value.is_finite() && value.abs() <= limit).then_some(value)
}

fn namespace<'a>(result: &'a ResolveResult<'a>) -> &'a str {
    match result {
        ResolveResult::Bound(ns) => ns.0,
        _ => "",
    }
}

/// Parses an XMP packet (embedded or a sidecar).
pub fn parse_xmp(bytes: &[u8]) -> Result<DescriptiveMetadata, String> {
    if bytes.len() > MAX_BLOCK_BYTES {
        return Err(format!("larger than {MAX_BLOCK_BYTES} bytes"));
    }
    // UTF-8 is required by XMP for sidecars and the common containers; a leading
    // byte order mark is allowed.
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_owned())?;
    let text = text.trim_start_matches('\u{feff}');
    let mut reader = NsReader::from_str(text);
    let mut out = DescriptiveMetadata::default();
    // Element stack: (namespace, local name).
    let mut stack: Vec<(String, String)> = Vec::new();
    let mut open: Option<Open> = None;

    loop {
        let (resolved, event) = reader.read_resolved_event().map_err(|e| e.to_string())?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let is_empty = matches!(event, Event::Empty(_));
                let ns = namespace(&resolved).to_owned();
                let local = e.local_name().as_ref().to_owned();
                let parent_is_description = stack
                    .last()
                    .is_some_and(|(pns, plocal)| pns == NS_RDF && plocal == "Description");
                // Simple properties written as attributes of rdf:Description.
                if ns == NS_RDF && local == "Description" {
                    for attr in e.attributes().flatten() {
                        let (attr_ns, attr_local) = reader.resolver().resolve_attribute(attr.key);
                        let Some(prop) = property(namespace(&attr_ns), attr_local.as_ref()) else {
                            continue;
                        };
                        // A value with an undeclared entity is skipped, not expanded.
                        let Ok(value) = attr.normalized_value(XmlVersion::Implicit1_0) else {
                            continue;
                        };
                        apply(
                            &mut out,
                            Open {
                                property: prop,
                                depth: 0,
                                text: value.into_owned(),
                                items: Vec::new(),
                                item: None,
                            },
                        );
                    }
                }
                if let Some(current) = open.as_mut() {
                    if ns == NS_RDF && local == "li" && stack.len() == current.depth + 2 {
                        let mut lang = None;
                        for attr in e.attributes().flatten() {
                            let (attr_ns, attr_local) = reader.resolver().resolve_attribute(attr.key);
                            if namespace(&attr_ns) == NS_XML && attr_local.as_ref() == "lang" {
                                lang = attr
                                    .normalized_value(XmlVersion::Implicit1_0)
                                    .ok()
                                    .map(|v| v.into_owned());
                            }
                        }
                        if is_empty {
                            current.items.push((lang, String::new()));
                        } else {
                            current.item = Some((lang, String::new()));
                        }
                    }
                } else if parent_is_description && let Some(prop) = property(&ns, &local) {
                    if is_empty {
                        // <xmp:Rating/> or an empty container: nothing to read.
                    } else {
                        open = Some(Open {
                            property: prop,
                            depth: stack.len(),
                            text: String::new(),
                            items: Vec::new(),
                            item: None,
                        });
                    }
                }
                if !is_empty {
                    if stack.len() >= MAX_DEPTH {
                        return Err("nested too deeply".into());
                    }
                    stack.push((ns, local));
                }
            }
            Event::End(_) => {
                stack.pop();
                if let Some(current) = open.as_mut() {
                    if stack.len() == current.depth + 2 {
                        // closing an rdf:li
                        if let Some(item) = current.item.take() {
                            current.items.push(item);
                        }
                    } else if stack.len() == current.depth
                        && let Some(done) = open.take()
                    {
                        apply(&mut out, done);
                    }
                }
            }
            Event::Text(ref t) => append_text(&mut open, stack.len(), &t.xml10_content()),
            Event::CData(ref t) => append_text(&mut open, stack.len(), t),
            Event::GeneralRef(ref r) => {
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c),
                    Ok(None) => match r.as_ref() {
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "amp" => Some('&'),
                        "apos" => Some('\''),
                        "quot" => Some('"'),
                        _ => None, // undeclared entity: dropped, never expanded
                    },
                    Err(_) => None,
                };
                if let Some(c) = resolved {
                    append_text(&mut open, stack.len(), c.encode_utf8(&mut [0u8; 4]));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    // A position needs both halves.
    out.position = out.position.filter(|(lat, lon)| !lat.is_nan() && !lon.is_nan());
    Ok(out)
}

/// Text belongs to the open property itself (simple value) or to its current
/// rdf:li item; text of deeper structures is ignored.
fn append_text(open: &mut Option<Open>, depth: usize, text: &str) {
    let Some(current) = open.as_mut() else {
        return;
    };
    if let Some((_, item)) = current.item.as_mut() {
        if depth == current.depth + 3 {
            item.push_str(text);
        }
    } else if depth == current.depth + 1 {
        current.text.push_str(text);
    }
}

/// Parses an IPTC-IIM block (application record 2). Text is UTF-8 when the
/// coded character set says so or when it is valid UTF-8, else Latin-1.
pub fn parse_iptc(mut data: &[u8]) -> DescriptiveMetadata {
    let mut out = DescriptiveMetadata::default();
    let mut utf8 = false;
    let mut creators = Vec::new();
    while data.len() >= 5 && data[0] == 0x1C {
        let record = data[1];
        let dataset = data[2];
        let mut len = usize::from(u16::from_be_bytes([data[3], data[4]]));
        let mut pos = 5;
        if len & 0x8000 != 0 {
            // Extended length: the next (len & 0x7fff) bytes hold the length.
            let n = len & 0x7fff;
            if n == 0 || n > 4 || data.len() < pos + n {
                break;
            }
            len = data[pos..pos + n]
                .iter()
                .fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
            pos += n;
        }
        let Some(value) = data.get(pos..pos.saturating_add(len)) else {
            break;
        };
        data = &data[pos + len..];
        if record == 1 && dataset == 90 {
            utf8 = value == b"\x1b%G";
            continue;
        }
        if record != 2 {
            continue;
        }
        let text = decode_iptc(value, utf8);
        match dataset {
            5 => out.title = clean(&text, MAX_SHORT),
            25 => add_keyword(&mut out.keywords, &text),
            80 => creators.extend(clean(&text, MAX_SHORT)),
            116 => out.copyright = clean(&text, MAX_SHORT),
            120 => out.description = clean(&text, MAX_LONG),
            _ => {}
        }
    }
    if !creators.is_empty() {
        out.creator = clean(&creators.join("; "), MAX_SHORT);
    }
    out
}

fn decode_iptc(value: &[u8], utf8: bool) -> String {
    match std::str::from_utf8(value) {
        Ok(text) => text.to_owned(),
        Err(_) if utf8 => String::from_utf8_lossy(value).into_owned(),
        // Latin-1: every byte is the code point of the same value.
        Err(_) => value.iter().map(|b| char::from(*b)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(body: &str) -> String {
        format!("<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='{NS_RDF}'>{body}</rdf:RDF></x:xmpmeta>")
    }

    #[test]
    fn xmp_elements_attributes_and_containers() {
        let xmp = packet(&format!(
            "<rdf:Description rdf:about='' xmlns:d='{NS_DC}' xmlns:a='{NS_XMP}' a:Rating='3'>
               <d:title><rdf:Alt><rdf:li xml:lang='de'>Titel</rdf:li><rdf:li xml:lang='x-default'>Title &amp; more</rdf:li></rdf:Alt></d:title>
               <d:creator><rdf:Seq><rdf:li>Doe, Jane</rdf:li><rdf:li>Roe</rdf:li></rdf:Seq></d:creator>
               <d:subject><rdf:Bag><rdf:li>a</rdf:li><rdf:li> b </rdf:li><rdf:li>a</rdf:li><rdf:li/></rdf:Bag></d:subject>
               <d:description><rdf:Alt><rdf:li xml:lang='fr'>Seul&#233;</rdf:li></rdf:Alt></d:description>
             </rdf:Description>
             <rdf:Description xmlns:lr='{NS_LR}'>
               <lr:hierarchicalSubject><rdf:Bag><rdf:li>Places|Zürich</rdf:li></rdf:Bag></lr:hierarchicalSubject>
             </rdf:Description>"
        ));
        let d = parse_xmp(xmp.as_bytes()).unwrap();
        assert_eq!(d.title.as_deref(), Some("Title & more"), "x-default wins, any prefix");
        assert_eq!(
            d.description.as_deref(),
            Some("Seulé"),
            "first alternative, char reference"
        );
        assert_eq!(d.creator.as_deref(), Some("Doe, Jane; Roe"));
        assert_eq!(d.keywords, ["a", "b", "Places/Zürich"]);
        assert_eq!(d.rating, Some(3));
    }

    #[test]
    fn apple_photos_time_and_place() {
        // As Apple Photos writes it with "Export IPTC as XMP".
        let xmp = packet(&format!(
            "<rdf:Description rdf:about='' xmlns:exif='{NS_EXIF}' xmlns:photoshop='{NS_PHOTOSHOP}'>
               <exif:GPSLatitude>47,22.2N</exif:GPSLatitude>
               <exif:GPSLongitude>8,32.4W</exif:GPSLongitude>
               <photoshop:DateCreated>2019-06-03T18:15:00+02:00</photoshop:DateCreated>
             </rdf:Description>"
        ));
        let d = parse_xmp(xmp.as_bytes()).unwrap();
        let (lat, lon) = d.position.unwrap();
        assert!((lat - 47.37).abs() < 1e-9 && (lon + 8.54).abs() < 1e-9, "{lat} {lon}");
        let taken = d.taken.unwrap();
        assert_eq!(taken.local_string(), "2019-06-03T18:15:00");
        assert_eq!(taken.source, imgstow_domain::CaptureTimeSource::XmpSidecar);
        // Seconds, decimals, and a half position that is dropped.
        assert_eq!(
            parse_gps("47,22,12S", true),
            Some(-(47.0 + 22.0 / 60.0 + 12.0 / 3600.0))
        );
        assert_eq!(parse_gps("8.54", false), Some(8.54));
        for bad in ["91,0N", "47,22.2E", "x", "47,22.2,1,1N", "NaN"] {
            assert_eq!(parse_gps(bad, true), None, "{bad}");
        }
        let half = packet(&format!(
            "<rdf:Description rdf:about='' xmlns:exif='{NS_EXIF}' exif:GPSLatitude='47,22.2N'/>"
        ));
        assert_eq!(parse_xmp(half.as_bytes()).unwrap().position, None);
    }

    #[test]
    fn xmp_ratings_and_simple_element_values() {
        for (raw, expected) in [
            ("5", Some(5)),
            ("-1", Some(-1)),
            ("2.0", Some(2)),
            ("7", None),
            ("x", None),
        ] {
            let xmp = packet(&format!(
                "<rdf:Description xmlns:xmp='{NS_XMP}'><xmp:Rating>{raw}</xmp:Rating></rdf:Description>"
            ));
            assert_eq!(parse_xmp(xmp.as_bytes()).unwrap().rating, expected, "{raw}");
        }
    }

    #[test]
    fn hostile_xmp_is_refused_or_harmless() {
        // An entity declared in a DTD is never expanded.
        let xxe = format!(
            "<!DOCTYPE x [<!ENTITY e SYSTEM 'file:///etc/passwd'>]>{}",
            packet(&format!(
                "<rdf:Description xmlns:dc='{NS_DC}'><dc:title><rdf:Alt><rdf:li>&e;ok</rdf:li></rdf:Alt></dc:title></rdf:Description>"
            ))
        );
        assert_eq!(parse_xmp(xxe.as_bytes()).unwrap().title.as_deref(), Some("ok"));
        let deep = format!("{}{}", "<a>".repeat(100), "</a>".repeat(100));
        assert!(parse_xmp(deep.as_bytes()).is_err());
        assert!(parse_xmp(&[0xff, 0xfe, 0x00]).is_err());
        assert!(parse_xmp(&vec![b' '; MAX_BLOCK_BYTES + 1]).is_err());
        let long = packet(&format!(
            "<rdf:Description xmlns:dc='{NS_DC}'><dc:title><rdf:Alt><rdf:li>{}\u{7}</rdf:li></rdf:Alt></dc:title></rdf:Description>",
            "x".repeat(MAX_SHORT + 50)
        ));
        let title = parse_xmp(long.as_bytes()).unwrap().title.unwrap();
        assert_eq!(title.chars().count(), MAX_SHORT);
    }

    #[test]
    fn iptc_records_and_character_sets() {
        fn dataset(record: u8, id: u8, value: &[u8]) -> Vec<u8> {
            let mut out = vec![0x1C, record, id];
            out.extend_from_slice(&(value.len() as u16).to_be_bytes());
            out.extend_from_slice(value);
            out
        }
        let mut latin = dataset(2, 120, b"Caf\xe9");
        latin.extend(dataset(2, 25, b"Gen\xe8ve"));
        latin.extend(dataset(2, 80, b"A"));
        latin.extend(dataset(2, 80, b"B"));
        let d = parse_iptc(&latin);
        assert_eq!(d.description.as_deref(), Some("Café"));
        assert_eq!(d.keywords, ["Genève"]);
        assert_eq!(d.creator.as_deref(), Some("A; B"));
        let mut utf8 = dataset(1, 90, b"\x1b%G");
        utf8.extend(dataset(2, 5, "Zürich".as_bytes()));
        assert_eq!(parse_iptc(&utf8).title.as_deref(), Some("Zürich"));
        // Truncated data stops without panicking.
        assert_eq!(
            parse_iptc(&[0x1C, 2, 5, 0xFF, 0xFF, b'x']),
            DescriptiveMetadata::default()
        );
    }

    #[test]
    fn containers_are_walked_without_trusting_lengths() {
        // A JPEG whose segment claims more bytes than there are.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF];
        jpeg.extend_from_slice(b"http://ns.adobe.com/xap/1.0/\0");
        assert!(embedded_blocks(&mut std::io::Cursor::new(jpeg), MediaFormat::Jpeg).is_err());
        // Not a JPEG at all.
        let text = b"not an image".to_vec();
        assert_eq!(
            embedded_blocks(&mut std::io::Cursor::new(text), MediaFormat::Jpeg).unwrap(),
            Blocks::default()
        );
        // Photoshop resources with a bogus size.
        assert_eq!(photoshop_iptc(b"8BIM\x04\x04\0\0\xff\xff\xff\xff"), None);
    }
}
