//! Property tests of the untrusted inputs (QA-06, ADR 0041): archive entry
//! names, JSON sidecars and sidecar names never panic, and an accepted entry
//! path always stays below the destination.

use imgstow_application::takeout::SidecarMatch;
use imgstow_takeout::archive::safe_components;
use imgstow_takeout::sidecar::{SidecarName, match_folder, parse};
use proptest::prelude::*;

proptest! {
    #[test]
    fn accepted_paths_stay_below_the_destination(name in "[a-zA-Z0-9./\\\\: _-]{0,80}") {
        if let Some(parts) = safe_components(&name) {
            for part in parts {
                prop_assert!(part != ".." && part != "." && !part.is_empty());
                prop_assert!(!part.contains('/') && !part.contains('\\') && !part.contains(':'));
            }
            prop_assert!(!name.starts_with('/'));
        }
    }

    #[test]
    fn json_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = parse(&bytes);
    }

    #[test]
    fn structured_json_never_panics(
        title in ".{0,40}",
        stamp in prop_oneof![Just("\"x\"".to_owned()), any::<i64>().prop_map(|n| n.to_string()), Just("null".to_owned())],
        lat in any::<f64>(),
        lon in any::<f64>(),
    ) {
        let json = format!(
            r#"{{"title":{},"photoTakenTime":{{"timestamp":{stamp}}},"geoData":{{"latitude":{},"longitude":{}}}}}"#,
            serde_json::to_string(&title).unwrap(),
            if lat.is_finite() { lat.to_string() } else { "0".into() },
            if lon.is_finite() { lon.to_string() } else { "0".into() },
        );
        let _ = parse(json.as_bytes());
    }

    #[test]
    fn matching_never_panics_and_finds_only_given_sidecars(
        media in proptest::collection::vec("[a-zA-Z0-9_(). -]{1,60}", 0..8),
        sidecars in proptest::collection::vec(("[a-zA-Z0-9_(). -]{1,60}", proptest::option::of("[a-zA-Z0-9_. ]{1,40}")), 0..8),
    ) {
        let names: Vec<SidecarName> = sidecars
            .iter()
            .map(|(n, t)| SidecarName { file_name: format!("{n}.json"), title: t.clone() })
            .collect();
        let result = match_folder(&media, &names, |_| false);
        prop_assert_eq!(result.len(), media.len());
        for m in result {
            if let SidecarMatch::Found(name) = m {
                prop_assert!(names.iter().any(|s| s.file_name == name));
            }
        }
    }
}
