//! Writing imgstow's marks into XMP sidecars (LIB-04.2/04.3, ADR 0038).
//!
//! An existing sidecar is changed, never replaced: every element and attribute
//! imgstow does not own is copied through unchanged, including unknown
//! namespaces, comments and the packet wrapper. imgstow's properties are removed
//! wherever they are and written again in one `rdf:Description` of its own.
//!
//! Ratings and keywords are shared with other programs and merged three-way.
//! imgstow records what it wrote last (`imgstow:Rating`, `imgstow:Tags`); a
//! value changed elsewhere since then is kept unless imgstow changed it too.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use imgstow_application::ports::SidecarMarks;
use quick_xml::events::attributes::Attribute;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, Writer, XmlVersion};

use crate::descriptive::MAX_BLOCK_BYTES;

const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
const NS_XMP: &str = "http://ns.adobe.com/xap/1.0/";
const NS_LR: &str = "http://ns.adobe.com/lightroom/1.0/";
const NS_XMLNS: &str = "http://www.w3.org/2000/xmlns/";
/// imgstow's own namespace (the same as in exports, ADR 0018).
pub const NS_IMGSTOW: &str = "urn:imgstow:xmp:1.0/";
const MAX_DEPTH: usize = 64;

/// A property imgstow owns in a sidecar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owned {
    Rating,
    Subject,
    Hierarchical,
    OwnRating,
    OwnTags,
    /// Any other property in imgstow's namespace (Favorite, Flag, …).
    Own,
}

fn owned(ns: &str, local: &str) -> Option<Owned> {
    match (ns, local) {
        (NS_XMP, "Rating") => Some(Owned::Rating),
        (NS_DC, "subject") => Some(Owned::Subject),
        (NS_LR, "hierarchicalSubject") => Some(Owned::Hierarchical),
        (NS_IMGSTOW, "Rating") => Some(Owned::OwnRating),
        (NS_IMGSTOW, "Tags") => Some(Owned::OwnTags),
        (NS_IMGSTOW, _) => Some(Owned::Own),
        _ => None,
    }
}

fn namespace<'a>(result: &'a ResolveResult<'a>) -> &'a str {
    match result {
        ResolveResult::Bound(ns) => ns.0,
        _ => "",
    }
}

/// Values of the owned properties found in the existing sidecar.
#[derive(Debug, Default)]
struct Found {
    rating: Option<String>,
    subject: Vec<String>,
    hierarchical: Vec<String>,
    own_rating: Option<u8>,
    own_tags: Option<Vec<String>>,
}

impl Found {
    fn take(&mut self, property: Owned, text: String, items: Vec<String>) {
        match property {
            Owned::Rating => self.rating = Some(text.trim().to_owned()),
            Owned::Subject => self.subject.extend(items),
            Owned::Hierarchical => self.hierarchical.extend(items),
            Owned::OwnRating => self.own_rating = text.trim().parse().ok(),
            Owned::OwnTags => self.own_tags.get_or_insert_with(Vec::new).extend(items),
            Owned::Own => {}
        }
    }
}

/// An owned property being skipped: its text and its rdf:li items are kept.
struct Skipping {
    property: Owned,
    /// Depth of the property element.
    depth: usize,
    text: String,
    items: Vec<String>,
    item: Option<String>,
}

fn escape(value: &str) -> String {
    quick_xml::escape::escape(value).into_owned()
}

fn rating_value(value: &str) -> Option<f64> {
    value.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The sidecar `existing` (or a new one) with `marks` merged in.
pub fn merge(existing: Option<&[u8]>, marks: &SidecarMarks) -> Result<Vec<u8>, String> {
    let existing = existing.filter(|b| !b.iter().all(u8::is_ascii_whitespace));
    let Some(bytes) = existing else {
        let mut out = String::new();
        out.push_str("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
        let _ = writeln!(
            out,
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"imgstow {}\">",
            env!("CARGO_PKG_VERSION")
        );
        out.push_str(" <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
        out.push_str(&description(&Found::default(), marks));
        out.push_str(" </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n");
        return Ok(out.into_bytes());
    };
    if bytes.len() > MAX_BLOCK_BYTES {
        return Err(format!("larger than {MAX_BLOCK_BYTES} bytes"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_owned())?;
    let bom = text.starts_with('\u{feff}');
    let text = text.trim_start_matches('\u{feff}');

    let mut reader = NsReader::from_str(text);
    let mut writer = Writer::new(Vec::with_capacity(text.len() + 1024));
    if bom {
        writer.get_mut().extend_from_slice("\u{feff}".as_bytes());
    }
    let mut found = Found::default();
    // Element stack: (namespace, local name).
    let mut stack: Vec<(String, String)> = Vec::new();
    // Events of the rdf:Description being copied, and whether anything of
    // another program is left in it.
    let mut buffer: Option<(Vec<Event<'static>>, bool)> = None;
    let mut skipping: Option<Skipping> = None;
    let mut rdf_seen = false;
    // The output of an RDF end tag is delayed until imgstow's description is in.
    let mut pending: Vec<Event<'static>> = Vec::new();
    let mut rdf_end_at: Option<usize> = None;

    loop {
        let (resolved, event) = reader.read_resolved_event().map_err(|e| e.to_string())?;
        let ns = namespace(&resolved).to_owned();
        match event {
            Event::Eof => break,
            Event::DocType(_) => return Err("a document type declaration is not allowed in XMP".into()),
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                let local = e.local_name().as_ref().to_owned();
                let depth = stack.len();
                if let Some(skip) = skipping.as_mut() {
                    if ns == NS_RDF && local == "li" && depth == skip.depth + 2 {
                        if empty {
                            skip.items.push(String::new());
                        } else {
                            skip.item = Some(String::new());
                        }
                    }
                } else {
                    let parent_is_rdf = stack.last().is_some_and(|(n, l)| n == NS_RDF && l == "RDF");
                    let parent_is_description =
                        stack.last().is_some_and(|(n, l)| n == NS_RDF && l == "Description") && buffer.is_some();
                    if ns == NS_RDF && local == "RDF" {
                        rdf_seen = true;
                    }
                    if parent_is_rdf && ns == NS_RDF && local == "Description" {
                        let (start, kept) = strip_description(&reader, e, &mut found)?;
                        if empty {
                            if kept {
                                emit(&mut writer, &mut pending, Event::Empty(start))?;
                            }
                        } else {
                            buffer = Some((vec![Event::Start(start)], kept));
                        }
                    } else if parent_is_description && let Some(property) = owned(&ns, &local) {
                        if !empty {
                            skipping = Some(Skipping {
                                property,
                                depth,
                                text: String::new(),
                                items: Vec::new(),
                                item: None,
                            });
                        }
                    } else {
                        if parent_is_description && let Some((_, kept)) = buffer.as_mut() {
                            *kept = true;
                        }
                        copy(&mut writer, &mut buffer, &mut pending, event.clone().into_owned())?;
                    }
                }
                if !empty {
                    if stack.len() >= MAX_DEPTH {
                        return Err("nested too deeply".into());
                    }
                    stack.push((ns, local));
                }
            }
            Event::End(_) => {
                let closed = stack.pop().ok_or("unbalanced end tag")?;
                let depth = stack.len();
                if let Some(skip) = skipping.as_mut() {
                    if depth == skip.depth + 2 {
                        if let Some(item) = skip.item.take() {
                            skip.items.push(item);
                        }
                    } else if depth == skip.depth
                        && let Some(done) = skipping.take()
                    {
                        found.take(done.property, done.text, done.items);
                    }
                    continue;
                }
                let closes_description = closed.0 == NS_RDF
                    && closed.1 == "Description"
                    && stack.last().is_some_and(|(n, l)| n == NS_RDF && l == "RDF");
                if closes_description && let Some((mut events, kept)) = buffer.take() {
                    if kept {
                        events.push(event.into_owned());
                        for e in events {
                            emit(&mut writer, &mut pending, e)?;
                        }
                    }
                    continue;
                }
                if closed.0 == NS_RDF && closed.1 == "RDF" && rdf_end_at.is_none() {
                    // imgstow's description goes in last, after every property was read.
                    rdf_end_at = Some(writer.get_ref().len());
                    pending.push(event.into_owned());
                    continue;
                }
                copy(&mut writer, &mut buffer, &mut pending, event.into_owned())?;
            }
            Event::Text(ref t) => {
                if let Some(skip) = skipping.as_mut() {
                    push_text(skip, stack.len(), &t.xml10_content());
                } else {
                    copy(&mut writer, &mut buffer, &mut pending, event.into_owned())?;
                }
            }
            Event::CData(ref t) => {
                if let Some(skip) = skipping.as_mut() {
                    push_text(skip, stack.len(), &t.xml10_content());
                } else {
                    copy(&mut writer, &mut buffer, &mut pending, event.into_owned())?;
                }
            }
            Event::GeneralRef(ref r) => {
                if let Some(skip) = skipping.as_mut() {
                    let c = match r.resolve_char_ref() {
                        Ok(Some(c)) => Some(c),
                        _ => match r.xml10_content().as_ref() {
                            "lt" => Some('<'),
                            "gt" => Some('>'),
                            "amp" => Some('&'),
                            "apos" => Some('\''),
                            "quot" => Some('"'),
                            _ => None,
                        },
                    };
                    if let Some(c) = c {
                        push_text(skip, stack.len(), c.encode_utf8(&mut [0u8; 4]));
                    }
                } else {
                    copy(&mut writer, &mut buffer, &mut pending, event.into_owned())?;
                }
            }
            other => copy(&mut writer, &mut buffer, &mut pending, other.into_owned())?,
        }
    }
    if !rdf_seen || rdf_end_at.is_none() {
        return Err("no rdf:RDF element: not an XMP packet".into());
    }
    let mut out = writer.into_inner();
    // Insert imgstow's description before the RDF end tag.
    let at = rdf_end_at.unwrap_or(out.len());
    let ours = description(&found, marks);
    let mut tail = out.split_off(at);
    // Whitespace left where imgstow's previous description was is dropped, so
    // that merging the same marks again gives the same bytes.
    while out.last().is_some_and(u8::is_ascii_whitespace) {
        out.pop();
    }
    out.extend_from_slice(b"\n");
    out.extend_from_slice(ours.as_bytes());
    out.extend_from_slice(b" ");
    out.append(&mut tail);
    // The delayed RDF end tag and everything after it.
    let mut rest = Writer::new(Vec::new());
    for e in pending {
        rest.write_event(e).map_err(|e| e.to_string())?;
    }
    out.extend(rest.into_inner());
    // Check the result parses before it is written anywhere.
    crate::descriptive::parse_xmp(&out).map_err(|e| format!("the merged sidecar is not valid: {e}"))?;
    Ok(out)
}

fn push_text(skip: &mut Skipping, depth: usize, text: &str) {
    if let Some(item) = skip.item.as_mut() {
        if depth == skip.depth + 3 {
            item.push_str(text);
        }
    } else if depth == skip.depth + 1 {
        skip.text.push_str(text);
    }
}

/// Writes an event, into the open description buffer if there is one.
fn copy(
    writer: &mut Writer<Vec<u8>>,
    buffer: &mut Option<(Vec<Event<'static>>, bool)>,
    pending: &mut Vec<Event<'static>>,
    event: Event<'static>,
) -> Result<(), String> {
    match buffer {
        Some((events, _)) => {
            events.push(event);
            Ok(())
        }
        None => emit(writer, pending, event),
    }
}

/// Writes an event; after the RDF end tag everything is delayed with it.
fn emit(writer: &mut Writer<Vec<u8>>, pending: &mut Vec<Event<'static>>, event: Event<'static>) -> Result<(), String> {
    if pending.is_empty() {
        writer.write_event(event).map_err(|e| e.to_string())
    } else {
        pending.push(event);
        Ok(())
    }
}

/// The start tag of an rdf:Description without imgstow's properties (their
/// values go into `found`), and whether another program's property is left.
fn strip_description(
    reader: &NsReader<&[u8]>,
    e: &BytesStart<'_>,
    found: &mut Found,
) -> Result<(BytesStart<'static>, bool), String> {
    let name = e.name().as_ref().to_owned();
    let mut start = BytesStart::new(name);
    let mut kept = false;
    for attr in e.attributes() {
        let attr = attr.map_err(|e| e.to_string())?;
        let (attr_ns, attr_local) = reader.resolver().resolve_attribute(attr.key);
        let attr_ns = namespace(&attr_ns).to_owned();
        let local = attr_local.as_ref().to_owned();
        let raw_key = attr.key.as_ref();
        let is_declaration = raw_key == "xmlns" || raw_key.starts_with("xmlns:") || attr_ns == NS_XMLNS;
        if !is_declaration && let Some(property) = owned(&attr_ns, &local) {
            let value = attr
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|e| e.to_string())?
                .into_owned();
            found.take(property, value, Vec::new());
            continue;
        }
        if !is_declaration && !(attr_ns == NS_RDF && local == "about") {
            kept = true;
        }
        start.push_attribute(Attribute {
            key: attr.key,
            value: attr.value.clone(),
        });
    }
    Ok((start.into_owned(), kept))
}

fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// imgstow's rdf:Description with the merged values.
fn description(found: &Found, marks: &SidecarMarks) -> String {
    // Rating: imgstow's value when it changed since imgstow last wrote it,
    // else whatever the sidecar has now (perhaps set by another program).
    let base_rating = found.own_rating.unwrap_or(0);
    let rating = if marks.rating != base_rating {
        (marks.rating > 0).then(|| marks.rating.to_string())
    } else {
        found
            .rating
            .clone()
            .filter(|r| rating_value(r).is_some_and(|v| v != 0.0))
    };

    // Keywords: tags imgstow added or removed since its last write are applied
    // to the sidecar's current keywords; others' keywords stay.
    let base: BTreeSet<String> = found.own_tags.clone().unwrap_or_default().into_iter().collect();
    let current: BTreeSet<String> = marks.tags.iter().cloned().collect();
    let added: BTreeSet<&String> = current.difference(&base).collect();
    let removed: BTreeSet<&String> = base.difference(&current).collect();
    let mut hierarchical: Vec<String> = Vec::new();
    for value in &found.hierarchical {
        let path: Vec<&str> = value.split('|').map(str::trim).filter(|p| !p.is_empty()).collect();
        let path = path.join("/");
        if !path.is_empty() && !removed.contains(&path) && !hierarchical.contains(&path) {
            hierarchical.push(path);
        }
    }
    for path in &added {
        if !hierarchical.contains(path) {
            hierarchical.push((*path).clone());
        }
    }
    let leaves_now: BTreeSet<&str> = hierarchical.iter().map(|p| leaf(p)).collect();
    let removed_leaves: BTreeSet<&str> = removed
        .iter()
        .map(|p| leaf(p))
        .filter(|l| !leaves_now.contains(l))
        .collect();
    let mut subject: Vec<String> = Vec::new();
    for value in &found.subject {
        let value = value.trim();
        if !value.is_empty() && !removed_leaves.contains(value) && !subject.iter().any(|s| s == value) {
            subject.push(value.to_owned());
        }
    }
    for l in &leaves_now {
        if !subject.iter().any(|s| s == l) {
            subject.push((*l).to_owned());
        }
    }

    let mut out = String::new();
    let _ = writeln!(out, "  <rdf:Description rdf:about=\"\"");
    let _ = writeln!(out, "    xmlns:rdf=\"{NS_RDF}\"");
    let _ = writeln!(out, "    xmlns:xmp=\"{NS_XMP}\"");
    let _ = writeln!(out, "    xmlns:dc=\"{NS_DC}\"");
    let _ = writeln!(out, "    xmlns:lr=\"{NS_LR}\"");
    let _ = writeln!(out, "    xmlns:imgstow=\"{NS_IMGSTOW}\"");
    if let Some(rating) = rating {
        let _ = writeln!(out, "    xmp:Rating=\"{}\"", escape(&rating));
    }
    let _ = writeln!(out, "    imgstow:Rating=\"{}\"", marks.rating);
    let _ = writeln!(
        out,
        "    imgstow:Favorite=\"{}\"",
        if marks.favorite { "True" } else { "False" }
    );
    let _ = writeln!(out, "    imgstow:Flag=\"{}\">", escape(&marks.flag));
    bag(&mut out, "dc:subject", &subject);
    // Lightroom separates levels with `|`: a tag with `|` in a level cannot be
    // written there without becoming another tag, so it stays in dc:subject
    // and imgstow:Tags only.
    let pipes: Vec<String> = hierarchical
        .iter()
        .filter(|p| !p.contains('|'))
        .map(|p| p.replace('/', "|"))
        .collect();
    bag(&mut out, "lr:hierarchicalSubject", &pipes);
    // Always written, even empty: it is the base of the next merge.
    let tags: Vec<String> = current.into_iter().collect();
    let _ = writeln!(out, "   <imgstow:Tags>\n    <rdf:Bag>");
    for t in &tags {
        let _ = writeln!(out, "     <rdf:li>{}</rdf:li>", escape(t));
    }
    let _ = writeln!(out, "    </rdf:Bag>\n   </imgstow:Tags>");
    out.push_str("  </rdf:Description>\n");
    out
}

fn bag(out: &mut String, property: &str, values: &[String]) {
    if values.is_empty() {
        return;
    }
    let _ = writeln!(out, "   <{property}>\n    <rdf:Bag>");
    for v in values {
        let _ = writeln!(out, "     <rdf:li>{}</rdf:li>", escape(v));
    }
    let _ = writeln!(out, "    </rdf:Bag>\n   </{property}>");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptive::parse_xmp;

    fn marks(rating: u8, tags: &[&str]) -> SidecarMarks {
        SidecarMarks {
            rating,
            favorite: false,
            flag: "none".into(),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        }
    }

    const FOREIGN: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="darktable">
 <!-- written by another program -->
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:darktable="http://darktable.sf.net/"
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:lr="http://ns.adobe.com/lightroom/1.0/"
    darktable:xmp_version="5"
    xmp:Rating="2">
   <darktable:history>
    <rdf:Seq><rdf:li darktable:operation="exposure"/></rdf:Seq>
   </darktable:history>
   <dc:title><rdf:Alt><rdf:li xml:lang="x-default">Lake &amp; hills</rdf:li></rdf:Alt></dc:title>
   <dc:subject><rdf:Bag><rdf:li>trip</rdf:li><rdf:li>Zürich</rdf:li></rdf:Bag></dc:subject>
   <lr:hierarchicalSubject><rdf:Bag><rdf:li>Places|Zürich</rdf:li></rdf:Bag></lr:hierarchicalSubject>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

    #[test]
    fn a_new_sidecar_carries_the_marks() {
        let mut m = marks(4, &["Family/Anna", "holiday"]);
        m.favorite = true;
        m.flag = "pick".into();
        let out = merge(None, &m).unwrap();
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(text.contains("imgstow:Favorite=\"True\""));
        assert!(text.contains("imgstow:Flag=\"pick\""));
        let read = parse_xmp(&out).unwrap();
        assert_eq!(read.rating, Some(4));
        assert_eq!(read.keywords, vec!["Anna", "holiday", "Family/Anna"]);
    }

    #[test]
    fn tags_with_a_pipe_stay_out_of_lightroom_levels() {
        // Found by the property tests: `|` separates Lightroom's levels, so
        // writing `A|B` there would read back as another tag and change the
        // sidecar on every merge.
        let m = marks(0, &["Events/A|B", "Places/Bern"]);
        let once = merge(None, &m).unwrap();
        let text = String::from_utf8(once.clone()).unwrap();
        assert!(text.contains("<rdf:li>Places|Bern</rdf:li>"));
        assert!(!text.contains("Events|A|B"));
        assert!(text.contains("<rdf:li>A|B</rdf:li>"), "the last level stays a keyword");
        assert!(
            text.contains("<rdf:li>Events/A|B</rdf:li>"),
            "imgstow keeps the whole tag"
        );
        assert_eq!(merge(Some(&once), &m).unwrap(), once);
        let removed = merge(Some(&once), &marks(0, &["Places/Bern"])).unwrap();
        assert!(!String::from_utf8(removed).unwrap().contains("A|B"));
    }

    #[test]
    fn unknown_content_is_kept_and_keywords_are_added() {
        let out = merge(Some(FOREIGN.as_bytes()), &marks(0, &["Family/Anna"])).unwrap();
        let text = String::from_utf8(out.clone()).unwrap();
        for kept in [
            "<!-- written by another program -->",
            "darktable:xmp_version=\"5\"",
            "<rdf:li darktable:operation=\"exposure\"/>",
            "Lake &amp; hills",
            "<?xpacket end=\"w\"?>",
        ] {
            assert!(text.contains(kept), "{kept} missing in {text}");
        }
        let read = parse_xmp(&out).unwrap();
        // imgstow has no rating yet: the other program's 2 stays.
        assert_eq!(read.rating, Some(2));
        assert_eq!(read.title.as_deref(), Some("Lake & hills"));
        for k in ["trip", "Zürich", "Anna", "Places/Zürich", "Family/Anna"] {
            assert!(read.keywords.iter().any(|x| x == k), "{k}: {:?}", read.keywords);
        }
        // Owned properties appear once, in imgstow's description.
        assert_eq!(text.matches("xmp:Rating=").count(), 1);
        assert_eq!(text.matches("<dc:subject>").count(), 1);
    }

    #[test]
    fn three_way_merge_keeps_changes_made_elsewhere() {
        let first = merge(Some(FOREIGN.as_bytes()), &marks(3, &["a", "b"])).unwrap();
        assert_eq!(parse_xmp(&first).unwrap().rating, Some(3));
        // Another program sets the rating to 5 and removes keyword "a".
        let edited = String::from_utf8(first)
            .unwrap()
            .replace("xmp:Rating=\"3\"", "xmp:Rating=\"5\"")
            // dc:subject and lr:hierarchicalSubject; imgstow:Tags (last) stays.
            .replacen("<rdf:li>a</rdf:li>", "", 2);
        // imgstow did not change its rating, but removed tag "b".
        let second = merge(Some(edited.as_bytes()), &marks(3, &["a"])).unwrap();
        let read = parse_xmp(&second).unwrap();
        assert_eq!(read.rating, Some(5), "the change made elsewhere stays");
        assert!(!read.keywords.iter().any(|k| k == "b"), "{:?}", read.keywords);
        assert!(
            !read.keywords.iter().any(|k| k == "a"),
            "removed elsewhere: {:?}",
            read.keywords
        );
        assert!(read.keywords.iter().any(|k| k == "trip"));
        // Now imgstow changes the rating: its value wins.
        let third = merge(Some(&second), &marks(1, &["a"])).unwrap();
        assert_eq!(parse_xmp(&third).unwrap().rating, Some(1));
        // Merging again changes nothing.
        let fourth = String::from_utf8(merge(Some(&third), &marks(1, &["a"])).unwrap()).unwrap();
        let fifth = String::from_utf8(merge(Some(fourth.as_bytes()), &marks(1, &["a"])).unwrap()).unwrap();
        assert_eq!(fourth, fifth);
    }

    #[test]
    fn imgstow_removes_its_own_rating_and_tags() {
        let first = merge(None, &marks(4, &["x/y"])).unwrap();
        let second = merge(Some(&first), &marks(0, &[])).unwrap();
        let read = parse_xmp(&second).unwrap();
        assert_eq!(read.rating, None);
        assert!(read.keywords.is_empty(), "{:?}", read.keywords);
    }

    #[test]
    fn files_that_are_not_safe_to_change_are_refused() {
        assert!(merge(Some(b"not xml at all <"), &marks(1, &[])).is_err());
        assert!(merge(Some(b"<a><b/></a>"), &marks(1, &[])).is_err(), "no rdf:RDF");
        let doctype = "<!DOCTYPE x [<!ENTITY e \"boom\">]><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"/></x:xmpmeta>";
        assert!(merge(Some(doctype.as_bytes()), &marks(1, &[])).is_err());
        assert!(merge(Some(&[0xff, 0xfe, 0x00]), &marks(1, &[])).is_err(), "not UTF-8");
    }

    #[test]
    fn descriptions_left_empty_are_dropped() {
        let ours = merge(None, &marks(2, &["t"])).unwrap();
        let again = merge(Some(&ours), &marks(2, &["t"])).unwrap();
        let text = String::from_utf8(again).unwrap();
        assert_eq!(text.matches("<rdf:Description").count(), 1, "{text}");
    }
}
