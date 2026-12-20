//! JSON sidecars of a Google Takeout export and how they are matched with
//! the media of a folder.
//!
//! Google writes one JSON file per medium, but its name follows several
//! rules that changed over the years:
//!
//! - `IMG_1.JPG.json`, since 2024 `IMG_1.JPG.supplemental-metadata.json`;
//! - long names cut to 51 characters, which can cut the supplement
//!   (`IMG_1.JPG.supplemental-met.json`) or the media name itself;
//! - the second medium of the same name is `IMG_1(1).JPG`, its sidecar
//!   `IMG_1.JPG(1).json` (the counter moves);
//! - an edited copy `IMG_1-edited.JPG` (the suffix is localized) has no
//!   sidecar of its own and shares the original's;
//! - the video of a Live Photo shares the photo's sidecar.
//!
//! Matching therefore never relies on the file name alone when names could
//! collide: the `title` inside the sidecar (the original name) decides
//! between candidates, and media that still match several sidecars get none.

use imgstow_application::takeout::SidecarMatch;
use serde::Deserialize;

/// The parts of a media sidecar imgstow uses.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaSidecar {
    pub title: Option<String>,
    pub description: Option<String>,
    pub taken_at: Option<i64>,
    pub gps: Option<(f64, f64)>,
    pub favorite: bool,
    pub trashed: bool,
}

/// What a JSON file in a Takeout folder is.
#[derive(Debug, Clone, PartialEq)]
pub enum Sidecar {
    Media(MediaSidecar),
    /// `metadata.json` (localized) of an album folder: its title.
    Album(String),
    Other,
}

#[derive(Deserialize)]
struct Raw {
    title: Option<String>,
    description: Option<String>,
    #[serde(rename = "photoTakenTime")]
    photo_taken_time: Option<Stamp>,
    #[serde(rename = "geoData")]
    geo_data: Option<Geo>,
    #[serde(rename = "geoDataExif")]
    geo_data_exif: Option<Geo>,
    #[serde(default)]
    favorited: bool,
    #[serde(default)]
    trashed: bool,
}

#[derive(Deserialize)]
struct Stamp {
    timestamp: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Geo {
    latitude: Option<f64>,
    longitude: Option<f64>,
}

/// Most characters of a description or title taken over.
const MAX_TEXT_CHARS: usize = 4000;

fn text(value: Option<String>) -> Option<String> {
    let value = value?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(
        trimmed
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(MAX_TEXT_CHARS)
            .collect(),
    )
}

fn position(geo: Option<Geo>) -> Option<(f64, f64)> {
    let geo = geo?;
    let (lat, lon) = (geo.latitude?, geo.longitude?);
    let valid = lat.is_finite() && lon.is_finite() && (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon);
    // Google writes 0/0 for "no position".
    (valid && (lat != 0.0 || lon != 0.0)).then_some((lat, lon))
}

/// Seconds since 1970, as a string or a number; implausible values are dropped.
fn timestamp(stamp: Option<Stamp>) -> Option<i64> {
    let value = stamp?.timestamp?;
    let seconds = match value {
        serde_json::Value::String(s) => s.trim().parse::<i64>().ok()?,
        serde_json::Value::Number(n) => n.as_i64()?,
        _ => return None,
    };
    // 1826 to 2200: anything else is a placeholder or garbage. Zero is Google's "unknown".
    (seconds != 0 && (-4_600_000_000..=7_258_118_400).contains(&seconds)).then_some(seconds)
}

/// Reads a JSON file of a Takeout folder. Unreadable or unknown JSON is
/// `Other`, never an error: it is only left unused.
pub fn parse(bytes: &[u8]) -> Sidecar {
    let Ok(raw) = serde_json::from_slice::<Raw>(bytes) else {
        return Sidecar::Other;
    };
    if raw.photo_taken_time.is_some() {
        return Sidecar::Media(MediaSidecar {
            title: text(raw.title),
            description: text(raw.description),
            taken_at: timestamp(raw.photo_taken_time),
            gps: position(raw.geo_data).or_else(|| position(raw.geo_data_exif)),
            favorite: raw.favorited,
            trashed: raw.trashed,
        });
    }
    match text(raw.title) {
        Some(title) => Sidecar::Album(title),
        None => Sidecar::Other,
    }
}

/// Suffixes Google adds to edited copies, in the export's language.
const EDITED: &[&str] = &[
    "-edited",
    "-bearbeitet",
    "-modifié",
    "-modificato",
    "-editado",
    "-bewerkt",
    "-redigert",
    "-redigeret",
    "-redigerad",
    "-muokattu",
    "-edytowane",
    "-upravené",
    "-upraveno",
    "-szerkesztett",
    "-editat",
    "-編集済み",
    "-수정됨",
];

/// The supplement Google appends to sidecar names since 2024.
const SUPPLEMENT: &str = ".supplemental-metadata";

/// Shortest name prefix that may stand for a cut name.
const MIN_CUT_LEN: usize = 30;

/// `name(3).ext` -> (`name.ext`, 3); names without a counter have 0.
fn split_counter(name: &str) -> (String, u32) {
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    if let Some(open) = stem.rfind('(')
        && stem.ends_with(')')
        && let Ok(n) = stem[open + 1..stem.len() - 1].parse::<u32>()
        && open > 0
    {
        return (format!("{}{ext}", &stem[..open]), n);
    }
    (name.to_owned(), 0)
}

/// A medium's name as its sidecar knows it: without counter and edited
/// suffix; plus the counter and whether it was an edited copy.
fn media_key(name: &str) -> (String, u32, bool) {
    let (base, counter) = split_counter(name);
    let (stem, ext) = match base.rfind('.') {
        Some(dot) if dot > 0 => (&base[..dot], &base[dot..]),
        _ => (base.as_str(), ""),
    };
    for suffix in EDITED {
        if let Some(original) = stem.strip_suffix(suffix)
            && !original.is_empty()
        {
            return (format!("{original}{ext}"), counter, true);
        }
    }
    (base, counter, false)
}

/// The keys a sidecar name may stand for (with and without a cut
/// supplement), and its counter. `None` for names that are not `*.json`.
fn sidecar_keys(name: &str) -> Option<(Vec<String>, u32)> {
    let stem = name.strip_suffix(".json")?;
    // The counter sits before `.json`: `IMG.JPG(1).json`,
    // `IMG.JPG.supplemental-metadata(1).json`.
    let (stem, counter) = match stem.rfind('(') {
        Some(open) if stem.ends_with(')') && open > 0 => match stem[open + 1..stem.len() - 1].parse::<u32>() {
            Ok(n) => (&stem[..open], n),
            Err(_) => (stem, 0),
        },
        _ => (stem, 0),
    };
    let mut keys = vec![stem.to_owned()];
    // Any cut of the supplement, down to `.s`.
    for len in (2..=SUPPLEMENT.len()).rev() {
        if let Some(rest) = stem.strip_suffix(&SUPPLEMENT[..len])
            && !rest.is_empty()
        {
            keys.push(rest.to_owned());
            break;
        }
    }
    Some((keys, counter))
}

fn stem_of(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

/// Whether a sidecar key stands for this media key: equal, the name without
/// its extension, or a cut of a long name.
fn key_matches(key: &str, media: &str) -> bool {
    key == media
        || key == stem_of(media)
        || (key.chars().count() >= MIN_CUT_LEN && media.len() > key.len() && media.starts_with(key))
}

/// A JSON file of a folder, as matching needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarName {
    pub file_name: String,
    /// The `title` inside it (the original name of the medium).
    pub title: Option<String>,
}

/// Matches the media of one folder with the media sidecars of that folder.
/// Returns one result per medium, in the given order.
pub fn match_folder(media: &[String], sidecars: &[SidecarName], is_video: impl Fn(&str) -> bool) -> Vec<SidecarMatch> {
    let parsed: Vec<(Vec<String>, u32, &SidecarName)> = sidecars
        .iter()
        .filter_map(|s| sidecar_keys(&s.file_name).map(|(keys, n)| (keys, n, s)))
        .collect();
    media
        .iter()
        .map(|name| {
            let (key, counter, _edited) = media_key(name);
            let mut candidates: Vec<&SidecarName> = parsed
                .iter()
                .filter(|(keys, n, _)| *n == counter && keys.iter().any(|k| key_matches(k, &key)))
                .map(|(_, _, s)| *s)
                .collect();
            candidates.dedup_by(|a, b| a.file_name == b.file_name);
            if candidates.is_empty() {
                // By title alone: the name in the export was changed but the
                // sidecar knows the original.
                candidates = parsed
                    .iter()
                    .filter(|(_, n, s)| *n == counter && s.title.as_deref() == Some(key.as_str()))
                    .map(|(_, _, s)| *s)
                    .collect();
            }
            if candidates.is_empty() && is_video(name) {
                // The video of a Live Photo shares the photo's sidecar.
                let stem = stem_of(&key);
                candidates = parsed
                    .iter()
                    .filter(|(_, n, s)| {
                        *n == counter && s.title.as_deref().is_some_and(|t| stem_of(t) == stem && t != key)
                    })
                    .map(|(_, _, s)| *s)
                    .collect();
            }
            match candidates.len() {
                0 => SidecarMatch::Missing,
                1 => SidecarMatch::Found(candidates[0].file_name.clone()),
                _ => {
                    let titled: Vec<&&SidecarName> = candidates
                        .iter()
                        .filter(|s| s.title.as_deref() == Some(key.as_str()))
                        .collect();
                    if titled.len() == 1 {
                        SidecarMatch::Found(titled[0].file_name.clone())
                    } else {
                        let mut names: Vec<String> = candidates.iter().map(|s| s.file_name.clone()).collect();
                        names.sort();
                        SidecarMatch::Ambiguous(names)
                    }
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(name: &str, title: &str) -> SidecarName {
        SidecarName {
            file_name: name.into(),
            title: Some(title.into()),
        }
    }

    fn one(media: &str, sidecars: &[SidecarName]) -> SidecarMatch {
        match_folder(&[media.to_owned()], sidecars, |n| {
            n.ends_with(".MOV") || n.ends_with(".mp4")
        })
        .pop()
        .unwrap()
    }

    fn found(name: &str) -> SidecarMatch {
        SidecarMatch::Found(name.into())
    }

    #[test]
    fn parses_media_and_album_sidecars() {
        let media = br#"{"title":"IMG_1.JPG","description":" Lake ","photoTakenTime":{"timestamp":"1567500000","formatted":"x"},
            "geoData":{"latitude":0.0,"longitude":0.0},"geoDataExif":{"latitude":47.37,"longitude":8.54},"favorited":true}"#;
        assert_eq!(
            parse(media),
            Sidecar::Media(MediaSidecar {
                title: Some("IMG_1.JPG".into()),
                description: Some("Lake".into()),
                taken_at: Some(1_567_500_000),
                gps: Some((47.37, 8.54)),
                favorite: true,
                trashed: false,
            })
        );
        assert_eq!(
            parse(br#"{"title":"Trip to Rome","date":{"timestamp":"1"}}"#),
            Sidecar::Album("Trip to Rome".into())
        );
        assert_eq!(parse(b"not json"), Sidecar::Other);
        assert_eq!(parse(br#"[1,2]"#), Sidecar::Other);
        // Placeholders and implausible times are dropped.
        let Sidecar::Media(m) =
            parse(br#"{"photoTakenTime":{"timestamp":"0"},"geoData":{"latitude":91,"longitude":1}}"#)
        else {
            panic!()
        };
        assert_eq!((m.taken_at, m.gps), (None, None));
        let Sidecar::Media(m) = parse(br#"{"photoTakenTime":{"timestamp":1700000000},"trashed":true}"#) else {
            panic!()
        };
        assert_eq!((m.taken_at, m.trashed), (Some(1_700_000_000), true));
    }

    #[test]
    fn matches_the_naming_rules() {
        let plain = [side("IMG_1.JPG.json", "IMG_1.JPG")];
        assert_eq!(one("IMG_1.JPG", &plain), found("IMG_1.JPG.json"));
        let supplemental = [side("IMG_1.JPG.supplemental-metadata.json", "IMG_1.JPG")];
        assert_eq!(
            one("IMG_1.JPG", &supplemental),
            found("IMG_1.JPG.supplemental-metadata.json")
        );
        let cut_supplement = [side(
            "IMG_20190603_181500.jpg.supplemental-me.json",
            "IMG_20190603_181500.jpg",
        )];
        assert_eq!(
            one("IMG_20190603_181500.jpg", &cut_supplement),
            found("IMG_20190603_181500.jpg.supplemental-me.json")
        );
        // The counter moves behind the extension.
        let counted = [
            side("IMG_1.JPG.json", "IMG_1.JPG"),
            side("IMG_1.JPG(1).json", "IMG_1.JPG"),
        ];
        assert_eq!(one("IMG_1(1).JPG", &counted), found("IMG_1.JPG(1).json"));
        assert_eq!(one("IMG_1.JPG", &counted), found("IMG_1.JPG.json"));
        let counted_new = [side("IMG_1.JPG.supplemental-metadata(1).json", "IMG_1.JPG")];
        assert_eq!(
            one("IMG_1(1).JPG", &counted_new),
            found("IMG_1.JPG.supplemental-metadata(1).json")
        );
        // Edited copies share the original's sidecar.
        assert_eq!(one("IMG_1-edited.JPG", &plain), found("IMG_1.JPG.json"));
        assert_eq!(one("IMG_1-bearbeitet.JPG", &plain), found("IMG_1.JPG.json"));
        // A long name cut to 51 characters.
        let long = "Screenshot_20190603-181500_Some Long App Name Here.png";
        let cut = [side("Screenshot_20190603-181500_Some Long App Nam.json", long)];
        assert_eq!(
            one(long, &cut),
            found("Screenshot_20190603-181500_Some Long App Nam.json")
        );
        // Without the extension.
        assert_eq!(
            one("photo.png", &[side("photo.json", "photo.png")]),
            found("photo.json")
        );
        // The Live Photo video shares the photo's sidecar.
        assert_eq!(
            one("IMG_7.MOV", &[side("IMG_7.HEIC.json", "IMG_7.HEIC")]),
            found("IMG_7.HEIC.json")
        );
        assert_eq!(
            one("IMG_7.JPG", &[side("IMG_8.JPG.json", "IMG_8.JPG")]),
            SidecarMatch::Missing
        );
    }

    #[test]
    fn titles_decide_and_ambiguity_is_reported() {
        // Two cut names that look the same: the title decides.
        let a = "Screenshot_20190603-181500_Some Long App Name A.png";
        let b = "Screenshot_20190603-181500_Some Long App Name B.png";
        let sidecars = [
            side("Screenshot_20190603-181500_Some Long App Na.json", a),
            side("Screenshot_20190603-181500_Some Long App Na(1).json", b),
        ];
        assert_eq!(
            one(a, &sidecars),
            found("Screenshot_20190603-181500_Some Long App Na.json")
        );
        // Two candidates with no title to tell them apart: none is used.
        let untitled = [
            SidecarName {
                file_name: "Screenshot_20190603-181500_Some Long App Name.json".into(),
                title: None,
            },
            SidecarName {
                file_name: "Screenshot_20190603-181500_Some Long App Name.png.json".into(),
                title: None,
            },
        ];
        assert!(matches!(
            one("Screenshot_20190603-181500_Some Long App Name.png", &untitled),
            SidecarMatch::Ambiguous(names) if names.len() == 2
        ));
        // A renamed file found by its title.
        assert_eq!(one("renamed.jpg", &[side("x.json", "renamed.jpg")]), found("x.json"));
    }

    #[test]
    fn short_prefixes_do_not_match() {
        assert_eq!(
            one("IMG_10.JPG", &[side("IMG_1.json", "IMG_1.JPG")]),
            SidecarMatch::Missing
        );
    }
}
