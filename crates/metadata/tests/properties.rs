//! Property tests of the parsers for untrusted input (QA-06, ADR 0041): XMP
//! (embedded and sidecars), IPTC-IIM, EXIF containers and the output of the
//! external tools. Damaged and arbitrary input must never panic; the sidecar
//! merge must keep its promises (valid XMP, idempotent, marks round-trip).
//! Failing cases are shrunk and kept in `properties.proptest-regressions`.

use imgstow_application::ports::SidecarMarks;
use imgstow_domain::MediaFormat;
use imgstow_metadata::descriptive::{embedded_blocks, parse_iptc, parse_xmp};
use imgstow_metadata::probe::{parse_ffprobe, parse_iso6709, parse_vipsheader};
use imgstow_metadata::{exif, sidecar};
use proptest::prelude::*;
use std::io::Cursor;
use std::path::PathBuf;

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name);
    std::fs::read(path).unwrap()
}

/// A real file with some bytes overwritten, cut short or both.
fn damaged(original: Vec<u8>) -> impl Strategy<Value = Vec<u8>> {
    let len = original.len();
    (
        prop::collection::vec((0..len, any::<u8>()), 0..24),
        prop::option::of(0..len),
    )
        .prop_map(move |(changes, cut)| {
            let mut bytes = original.clone();
            for (at, value) in changes {
                bytes[at] = value;
            }
            if let Some(cut) = cut {
                bytes.truncate(cut);
            }
            bytes
        })
}

/// Tag segments with characters that need escaping in XML and the separators
/// other programs use.
fn tag() -> impl Strategy<Value = String> {
    prop::collection::vec("[a-zA-Z0-9äöüé&<>\"'|;,.-]{1,8}", 1..4).prop_map(|s| s.join("/"))
}

fn marks() -> impl Strategy<Value = SidecarMarks> {
    (
        0u8..=5,
        any::<bool>(),
        prop::sample::select(vec!["none", "pick", "reject"]),
        prop::collection::btree_set(tag(), 0..5),
    )
        .prop_map(|(rating, favorite, flag, tags)| SidecarMarks {
            rating,
            favorite,
            flag: flag.to_owned(),
            tags: tags.into_iter().collect(),
        })
}

const FOREIGN: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:darktable="http://darktable.sf.net/"
    xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/"
    darktable:xmp_version="5" xmp:Rating="2">
   <darktable:history><rdf:Seq><rdf:li darktable:operation="exposure"/></rdf:Seq></darktable:history>
   <dc:subject><rdf:Bag><rdf:li>trip</rdf:li></rdf:Bag></dc:subject>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

/// What other programs see of a tag: the path, or only its last level when a
/// level contains `|` (Lightroom's separator, see `sidecar::merge`).
fn visible(tag: &str) -> &str {
    if tag.contains('|') {
        tag.rsplit('/').next().unwrap_or(tag)
    } else {
        tag
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// Time and place in sidecars (ADR 0052): positions are always within
    /// range and complete, whatever the GPS text says.
    #[test]
    fn sidecar_positions_are_valid(
        lat in prop_oneof!["[0-9]{1,3},[0-9]{1,2}(\\.[0-9]{1,4})?[NSEWX]", "[0-9,.NSEW-]{0,20}", "\\PC{0,30}"],
        lon in prop_oneof!["[0-9]{1,3},[0-9]{1,2}(,[0-9]{1,2})?[NSEWX]", "-?[0-9]{1,3}\\.[0-9]{1,6}", "\\PC{0,30}"],
        date in "\\PC{0,30}",
    ) {
        let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('\'', "&apos;");
        let xmp = format!(
            "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
             <rdf:Description rdf:about='' xmlns:exif='http://ns.adobe.com/exif/1.0/' xmlns:photoshop='http://ns.adobe.com/photoshop/1.0/' \
             exif:GPSLatitude='{}' exif:GPSLongitude='{}' photoshop:DateCreated='{}'/></rdf:RDF></x:xmpmeta>",
            escape(&lat), escape(&lon), escape(&date)
        );
        if let Ok(d) = parse_xmp(xmp.as_bytes())
            && let Some((la, lo)) = d.position
        {
            prop_assert!(la.is_finite() && lo.is_finite());
            prop_assert!((-90.0..=90.0).contains(&la) && (-180.0..=180.0).contains(&lo));
        }
    }

    #[test]
    fn xmp_and_iptc_never_panic_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let _ = parse_xmp(&bytes);
        let _ = parse_iptc(&bytes);
        let _ = sidecar::merge(Some(&bytes), &SidecarMarks::default());
    }

    #[test]
    fn damaged_sidecars_never_panic(bytes in damaged(fixture("sidecar.xmp")), marks in marks()) {
        let _ = parse_xmp(&bytes);
        if let Ok(merged) = sidecar::merge(Some(&bytes), &marks) {
            prop_assert!(parse_xmp(&merged).is_ok(), "a merged sidecar is valid XMP");
        }
    }

    #[test]
    fn new_sidecars_carry_exactly_the_marks(marks in marks()) {
        let xmp = sidecar::merge(None, &marks).unwrap();
        let parsed = parse_xmp(&xmp).unwrap();
        prop_assert_eq!(parsed.rating.unwrap_or(0), marks.rating as i8);
        for tag in &marks.tags {
            prop_assert!(parsed.keywords.iter().any(|k| k == visible(tag)), "{tag} missing in {:?}", parsed.keywords);
        }
        // Merging the same marks again changes nothing.
        prop_assert_eq!(sidecar::merge(Some(&xmp), &marks).unwrap(), xmp);
    }

    #[test]
    fn foreign_sidecars_keep_their_content_and_converge(first in marks(), second in marks()) {
        let once = sidecar::merge(Some(FOREIGN.as_bytes()), &first).unwrap();
        let text = String::from_utf8(once.clone()).unwrap();
        prop_assert!(text.contains(r#"darktable:operation="exposure""#), "foreign content is kept");
        prop_assert_eq!(sidecar::merge(Some(&once), &first).unwrap(), once.clone(), "idempotent");
        let twice = sidecar::merge(Some(&once), &second).unwrap();
        prop_assert_eq!(sidecar::merge(Some(&twice), &second).unwrap(), twice.clone(), "idempotent after a change");
        let parsed = parse_xmp(&twice).unwrap();
        // A rating imgstow did not change stays as the other program wrote it.
        // FOREIGN has rating 2, which the first merge keeps unless it set one.
        let after_first = if first.rating != 0 { first.rating } else { 2 };
        let expected = if second.rating != first.rating { second.rating } else { after_first };
        prop_assert_eq!(parsed.rating.unwrap_or(0), expected as i8);
        for tag in &second.tags {
            prop_assert!(parsed.keywords.iter().any(|k| k == visible(tag)), "{tag} missing in {:?}", parsed.keywords);
        }
    }

    #[test]
    fn damaged_photos_never_panic(bytes in damaged(fixture("exif-full-rot6.jpg"))) {
        let _ = exif::read_from(Cursor::new(&bytes));
        let _ = embedded_blocks(&mut Cursor::new(&bytes), MediaFormat::Jpeg);
    }

    #[test]
    fn damaged_containers_never_panic(
        (format, bytes) in prop_oneof![
            damaged(fixture("xmp-iptc.jpg")).prop_map(|b| (MediaFormat::Jpeg, b)),
            damaged(fixture("xmp.png")).prop_map(|b| (MediaFormat::Png, b)),
            damaged(fixture("format-rot6.webp")).prop_map(|b| (MediaFormat::Webp, b)),
            damaged(fixture("format-rot6.tif")).prop_map(|b| (MediaFormat::Tiff, b)),
            damaged(fixture("photo.avif")).prop_map(|b| (MediaFormat::Avif, b)),
        ]
    ) {
        let _ = exif::read_from(Cursor::new(&bytes));
        let _ = embedded_blocks(&mut Cursor::new(&bytes), format);
    }

    #[test]
    fn arbitrary_containers_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..1024)) {
        let _ = exif::read_from(Cursor::new(&bytes));
        for format in [MediaFormat::Jpeg, MediaFormat::Png, MediaFormat::Webp, MediaFormat::Tiff, MediaFormat::Heif, MediaFormat::Avif] {
            let _ = embedded_blocks(&mut Cursor::new(&bytes), format);
        }
    }

    #[test]
    fn tool_output_never_panics(text in "\\PC{0,400}") {
        let _ = parse_vipsheader(&text);
        let _ = parse_ffprobe(&text);
        let _ = parse_iso6709(&text);
    }

    #[test]
    fn iso6709_positions_are_in_range(text in "[+-][0-9]{1,3}\\.[0-9]{1,6}[+-][0-9]{1,3}\\.[0-9]{1,6}(\\+[0-9.]{1,5})?/?") {
        if let Some((lat, lon)) = parse_iso6709(&text) {
            prop_assert!((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon), "{lat} {lon}");
        }
    }
}
