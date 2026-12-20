//! Property tests of the domain's parsers for user and file-system input
//! (QA-06, ADR 0041): relative media paths, tags, album names, search text and
//! scan filter patterns. Arbitrary input must never panic; what is accepted
//! must keep the documented invariants.

use imgstow_domain::filter::matches_pattern;
use imgstow_domain::organize::{MAX_TAG_CHARS, MAX_TAG_DEPTH};
use imgstow_domain::search::MAX_SEARCH_TERMS;
use imgstow_domain::{AlbumName, RelativeMediaPath, ScanFilter, SearchTerms, TagPath};
use proptest::prelude::*;
use std::time::{Duration, Instant};

/// Path-like text: segments of letters, dots, separators, Unicode, controls.
fn path_like() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            "[a-zA-Z0-9_ -]{1,6}",
            Just(".".to_owned()),
            Just("..".to_owned()),
            Just(String::new()),
            Just("C:".to_owned()),
            Just("\\\\server".to_owned()),
            "\\PC{1,4}",
            "[\\x00-\\x1f]{1}",
        ],
        0..6,
    )
    .prop_map(|parts| parts.join("/"))
}

/// Splits an FTS5 query into its quoted phrases; `None` if anything is outside
/// a phrase or a phrase is not closed.
fn phrases(query: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut chars = query.chars().peekable();
    loop {
        match chars.next() {
            None => return Some(out),
            Some(' ') if !out.is_empty() => continue,
            Some('"') => {}
            Some(_) => return None,
        }
        let mut phrase = String::new();
        loop {
            match chars.next()? {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    phrase.push('"');
                }
                '"' => break,
                c => phrase.push(c),
            }
        }
        out.push(phrase);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    /// XMP dates of sidecars (ADR 0052): anything is parsed without panic, and
    /// an accepted date keeps its wall-clock time and a valid offset.
    #[test]
    fn xmp_dates_parse_safely(text in prop_oneof![
        "[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}(:[0-9]{2}(\\.[0-9]{1,6})?)?(Z|[+-][0-9]{2}:[0-9]{2})?",
        "\\PC{0,40}",
        any::<String>(),
    ]) {
        if let Some(t) = imgstow_domain::CaptureTime::from_xmp(&text, imgstow_domain::CaptureTimeSource::XmpSidecar) {
            prop_assert!(t.local.year() >= 1826);
            prop_assert!(text.starts_with(&t.local_string()[..16]));
        }
    }

    #[test]
    fn accepted_paths_stay_below_their_root(text in prop_oneof![path_like(), "\\PC{0,40}", any::<String>()]) {
        if let Ok(path) = RelativeMediaPath::new(text.clone()) {
            prop_assert_eq!(path.as_str(), text.as_str(), "accepted text is kept as is");
            prop_assert!(!text.starts_with('/') && !text.starts_with("\\\\") && !text.contains('\0'));
            let bytes = text.as_bytes();
            prop_assert!(!(bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'), "drive letter in {text:?}");
            for component in path.components() {
                prop_assert!(!component.is_empty() && component != "." && component != "..", "{component:?} in {text:?}");
            }
            // Folder and name put together give the path again.
            let joined = if path.parent().is_empty() {
                path.file_name().to_owned()
            } else {
                format!("{}/{}", path.parent(), path.file_name())
            };
            prop_assert_eq!(joined, text.clone());
            // The serialized form goes through the same check.
            let json = serde_json::to_string(&path).unwrap();
            prop_assert_eq!(serde_json::from_str::<RelativeMediaPath>(&json).unwrap(), path.clone());
            let _ = path.collision_key();
        } else {
            // Refused text is refused when deserialized too.
            prop_assert!(serde_json::from_str::<RelativeMediaPath>(&serde_json::to_string(&text).unwrap()).is_err());
        }
    }

    #[test]
    fn paths_from_components_keep_the_components(parts in prop::collection::vec("\\PC{0,6}", 0..5)) {
        if let Ok(path) = RelativeMediaPath::from_components(parts.iter().map(String::as_str)) {
            prop_assert_eq!(path.components().collect::<Vec<_>>(), parts.iter().map(String::as_str).collect::<Vec<_>>());
        }
    }

    #[test]
    fn tags_are_normalized_and_stable(text in prop_oneof![
        prop::collection::vec("[ a-zA-Zäé|&<>-]{0,8}", 0..12).prop_map(|p| p.join("/")),
        "\\PC{0,60}",
        any::<String>(),
    ]) {
        if let Ok(tag) = TagPath::new(&text) {
            let s = tag.as_str();
            prop_assert!(!s.is_empty() && !s.chars().any(char::is_control));
            prop_assert!(s.split('/').all(|seg| !seg.is_empty() && seg == seg.trim()), "{s:?}");
            prop_assert!(s.split('/').count() <= MAX_TAG_DEPTH);
            prop_assert!(s.chars().count() <= MAX_TAG_CHARS);
            // Accepting the stored form again changes nothing.
            prop_assert_eq!(TagPath::new(s).unwrap(), tag.clone());
        }
    }

    #[test]
    fn album_names_are_stable(text in prop_oneof!["\\PC{0,60}", any::<String>()]) {
        if let Ok(name) = AlbumName::new(&text) {
            prop_assert_eq!(AlbumName::new(name.as_str()).unwrap(), name.clone());
            let _ = name.key();
        }
    }

    #[test]
    fn search_terms_are_bounded_and_quoted(text in prop_oneof!["[ a-z\"*()^:-]{0,60}", "\\PC{0,220}", any::<String>()]) {
        if let Ok(search) = SearchTerms::parse(&text) {
            let terms = search.terms();
            prop_assert!(!terms.is_empty() && terms.len() <= MAX_SEARCH_TERMS);
            prop_assert!(terms.iter().all(|t| !t.is_empty() && !t.chars().any(char::is_whitespace)));
            // The index query is quoted phrases only, one per long term: no
            // FTS5 operator can slip in.
            let short: Vec<&str> = search.short_terms().collect();
            let long: Vec<String> = terms.iter().filter(|t| !short.contains(&t.as_str())).cloned().collect();
            match search.fts_query() {
                Some(query) => prop_assert_eq!(phrases(&query), Some(long), "{}", query),
                None => prop_assert!(long.is_empty()),
            }
        }
    }

    #[test]
    fn literal_patterns_match_themselves(literal in "[a-zA-Z0-9_.-]{1,10}(/[a-zA-Z0-9_.-]{1,10}){0,3}") {
        prop_assert!(matches_pattern(&literal, &literal));
        prop_assert!(matches_pattern(&literal.to_ascii_uppercase(), &literal), "ASCII case is ignored");
        prop_assert!(matches_pattern("**", &literal));
        prop_assert!(matches_pattern(&format!("**/{literal}"), &literal), "**/ may match nothing");
        prop_assert!(matches_pattern("*", &literal), "a name pattern applies to the last level");
        if let Some((folder, _)) = literal.split_once('/') {
            prop_assert!(!matches_pattern(&format!("{folder}/*"), &format!("{folder}/a/b")), "* stops at /");
        }
    }

    #[test]
    fn patterns_finish_quickly(pattern in "[a*?/]{0,40}", path in "[ab/]{0,200}", stars in 1usize..30) {
        // Memoised matching: the work is bounded by pattern × path length.
        let started = Instant::now();
        let _ = matches_pattern(&pattern, &path);
        let _ = matches_pattern(&("*a".repeat(stars) + "**/" + &"?".repeat(stars) + "/*b"), &path);
        prop_assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn filters_never_panic(
        include in prop::collection::vec("\\PC{0,20}", 0..4),
        exclude in prop::collection::vec("\\PC{0,20}", 0..4),
        path in "\\PC{0,40}",
    ) {
        if let Ok(filter) = (ScanFilter { include, exclude }).normalized() {
            let _ = filter.accepts_file(&path);
            let _ = filter.excludes_folder(&path);
            let _ = filter.leaves_out(&path);
        }
    }
}
