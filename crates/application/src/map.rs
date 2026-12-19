//! Map view (LIB-02.6, ADR 0040): media with a GPS position, grouped per
//! zoom level, and the choice of an online tile provider. Positions never
//! leave imgstow; only the browser loads tiles, and only after the user chose
//! a provider.

use imgstow_domain::LibraryId;

use crate::model::{GeoArea, MapSettings, MapTiles, MapView, TimelineFilter};
use crate::service::App;
use crate::{AppError, AppResult};

const SETTING: &str = "map.tiles";
/// Highest zoom the map offers (street level).
pub const MAX_ZOOM: u8 = 19;
/// Edge of a cluster cell in screen pixels at its zoom level.
const CELL_PIXELS: f64 = 64.0;
const MAX_TEMPLATE: usize = 500;
const MAX_ATTRIBUTION: usize = 200;

impl MapTiles {
    /// URL template, credit and highest zoom; `None` offline.
    pub fn source(&self) -> Option<(String, String, u8)> {
        match self {
            Self::Offline => None,
            Self::OpenStreetMap => Some((
                "https://tile.openstreetmap.org/{z}/{x}/{y}.png".into(),
                "© OpenStreetMap contributors".into(),
                19,
            )),
            // Web Mercator tiles of the national map (free with the credit).
            Self::Swisstopo => Some((
                "https://wmts.geo.admin.ch/1.0.0/ch.swisstopo.pixelkarte-farbe/default/current/3857/{z}/{x}/{y}.jpeg"
                    .into(),
                "© swisstopo".into(),
                18,
            )),
            Self::Custom {
                url_template,
                attribution,
            } => Some((url_template.clone(), attribution.clone(), MAX_ZOOM)),
        }
    }

    /// The origin (`https://host[:port]`) images may be loaded from.
    pub fn origin(&self) -> Option<String> {
        let (url, _, _) = self.source()?;
        let rest = url.strip_prefix("https://")?;
        let host = rest.split('/').next()?;
        Some(format!("https://{host}"))
    }

    fn check(&self) -> AppResult<()> {
        let Self::Custom {
            url_template,
            attribution,
        } = self
        else {
            return Ok(());
        };
        let invalid = |m: &str| Err(AppError::InvalidInput(m.into()));
        if url_template.len() > MAX_TEMPLATE || attribution.trim().is_empty() || attribution.len() > MAX_ATTRIBUTION {
            return invalid("a tile URL of up to 500 characters and a credit of 1 to 200 characters are needed");
        }
        let Some(rest) = url_template.strip_prefix("https://") else {
            return invalid("the tile URL must start with https://");
        };
        let host = rest.split('/').next().unwrap_or_default();
        let host_ok = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
        if !host_ok {
            return invalid("the tile URL needs a plain host name");
        }
        for part in ["{z}", "{x}", "{y}"] {
            if url_template.matches(part).count() != 1 {
                return invalid("the tile URL needs {z}, {x} and {y} once each");
            }
        }
        let rest = url_template.replace("{z}", "").replace("{x}", "").replace("{y}", "");
        if rest.contains(['{', '}', '"', '\'', ' ', '<', '>', '\\']) || rest.chars().any(char::is_control) {
            return invalid("the tile URL contains characters that are not allowed");
        }
        Ok(())
    }
}

impl App {
    pub async fn map_settings(&self) -> AppResult<MapSettings> {
        let tiles = self.stored_tiles().await?;
        Ok(settings(tiles))
    }

    /// Chooses where the map's background comes from (an explicit decision of
    /// the user; offline undoes it).
    pub async fn set_map_tiles(&self, tiles: MapTiles) -> AppResult<MapSettings> {
        tiles.check()?;
        let value = serde_json::to_string(&tiles).map_err(AppError::internal)?;
        self.inner.catalog.put_server_setting(SETTING, &value).await?;
        self.inner
            .catalog
            .append_audit(
                "map.tiles",
                "server",
                serde_json::to_value(&tiles).map_err(AppError::internal)?,
            )
            .await?;
        self.remember_tile_origin(&tiles);
        Ok(settings(tiles))
    }

    /// The origin tiles may be loaded from now (for the page's security policy).
    pub fn tile_origin(&self) -> Option<String> {
        self.inner.tile_origin.read().ok().and_then(|o| o.clone())
    }

    /// Reads the stored choice (at start).
    pub(crate) async fn load_tile_origin(&self) -> AppResult<()> {
        let tiles = self.stored_tiles().await?;
        self.remember_tile_origin(&tiles);
        Ok(())
    }

    fn remember_tile_origin(&self, tiles: &MapTiles) {
        if let Ok(mut origin) = self.inner.tile_origin.write() {
            *origin = tiles.origin();
        }
    }

    async fn stored_tiles(&self) -> AppResult<MapTiles> {
        Ok(match self.inner.catalog.server_setting(SETTING).await? {
            // A setting from a newer version that is not understood: offline.
            Some(value) => serde_json::from_str(&value).unwrap_or_default(),
            None => MapTiles::Offline,
        })
    }

    /// Media of the filter in the visible `area`, grouped for `zoom`.
    pub async fn map(&self, library: LibraryId, filter: TimelineFilter, area: GeoArea, zoom: u8) -> AppResult<MapView> {
        if zoom > MAX_ZOOM {
            return Err(AppError::InvalidInput(format!("zoom must be 0 to {MAX_ZOOM}")));
        }
        let filter = self.check_timeline_filter(library, filter).await?;
        // A tile is 256 pixels and spans 360 / 2^zoom degrees of longitude.
        let cell = 360.0 / f64::from(1u32 << zoom) / (256.0 / CELL_PIXELS);
        let visible = TimelineFilter {
            area: Some(area),
            ..filter.clone()
        };
        let clusters = self.inner.catalog.map_clusters(library, &visible, cell).await?;
        let (located, unlocated) = self.inner.catalog.map_counts(library, &filter).await?;
        Ok(MapView {
            clusters,
            located,
            unlocated,
        })
    }
}

fn settings(tiles: MapTiles) -> MapSettings {
    let source = tiles.source();
    MapSettings {
        url_template: source.as_ref().map(|s| s.0.clone()),
        attribution: source.as_ref().map(|s| s.1.clone()),
        // Offline, the outline is coarse, but markers still split up when zooming in.
        max_zoom: source.map_or(12, |s| s.2),
        tiles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(url: &str) -> MapTiles {
        MapTiles::Custom {
            url_template: url.into(),
            attribution: "© Someone".into(),
        }
    }

    #[test]
    fn only_plain_https_templates_are_accepted() {
        assert!(custom("https://tiles.example.org/{z}/{x}/{y}.png").check().is_ok());
        assert!(
            custom("https://a.example.org:8443/map/{z}/{x}/{y}.png?style=1")
                .check()
                .is_ok()
        );
        for bad in [
            "http://tiles.example.org/{z}/{x}/{y}.png",
            "https://tiles.example.org/{z}/{x}.png",
            "https://tiles.example.org/{z}/{x}/{y}/{y}.png",
            "https://tiles.example.org/{z}/{x}/{y}.png' onerror='x",
            "https://user@tiles.example.org/{z}/{x}/{y}.png",
            "https:///{z}/{x}/{y}",
            "https://tiles.example.org/{z}/{x}/{y}{s}.png",
        ] {
            assert!(custom(bad).check().is_err(), "{bad}");
        }
    }

    #[test]
    fn the_origin_is_the_tile_host() {
        assert_eq!(MapTiles::Offline.origin(), None);
        assert_eq!(
            MapTiles::OpenStreetMap.origin().as_deref(),
            Some("https://tile.openstreetmap.org")
        );
        assert_eq!(
            MapTiles::Swisstopo.origin().as_deref(),
            Some("https://wmts.geo.admin.ch")
        );
        assert_eq!(
            custom("https://a.example.org:8443/m/{z}/{x}/{y}").origin().as_deref(),
            Some("https://a.example.org:8443")
        );
    }

    #[test]
    fn areas_are_parsed_and_checked() {
        let area = GeoArea::parse("46.5,7.1,47.2,8.4").unwrap();
        assert_eq!(area.degrees(), (46.5, 7.1, 47.2, 8.4));
        assert!(GeoArea::parse("47,170,48,-170").is_ok(), "across the 180° meridian");
        for bad in ["", "1,2,3", "91,0,92,1", "48,0,47,1", "0,-181,1,0", "a,b,c,d"] {
            assert!(GeoArea::parse(bad).is_err(), "{bad}");
        }
    }

    use proptest::prelude::*;

    /// Template-like text from fragments that matter to a URL or a policy.
    fn template() -> impl Strategy<Value = String> {
        let fragment = prop_oneof![
            "[a-z0-9.-]{1,8}",
            Just("{z}".to_owned()),
            Just("{x}".to_owned()),
            Just("{y}".to_owned()),
            Just("/".to_owned()),
            Just(":8443".to_owned()),
            prop::sample::select(vec![
                ";", ",", " ", "'", "\"", "@", "?", "#", "*", "{", "}", "\\", "\n", "%20"
            ])
            .prop_map(str::to_owned),
            "\\PC{1,2}",
        ];
        let loose = (
            prop::sample::select(vec!["https://", "http://", "https:/", ""]),
            prop::collection::vec(fragment.clone(), 0..12),
        )
            .prop_map(|(scheme, parts)| format!("{scheme}{}", parts.concat()));
        // Nearly valid: a host and the three placeholders, with anything
        // between them.
        let near = (
            "[a-z0-9.-]{1,10}(:[0-9]{2,5})?",
            prop::collection::vec(prop::collection::vec(fragment, 0..3).prop_map(|p| p.concat()), 4),
        )
            .prop_map(|(host, gaps)| {
                format!(
                    "https://{host}/{}{{z}}{}{{x}}{}{{y}}{}",
                    gaps[0], gaps[1], gaps[2], gaps[3]
                )
            });
        prop_oneof![loose, near]
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2048, ..ProptestConfig::default() })]

        /// An accepted template only ever widens the page's policy by one plain
        /// https origin.
        #[test]
        fn accepted_templates_give_a_plain_origin(url in template()) {
            let tiles = custom(&url);
            if tiles.check().is_ok() {
                let origin = tiles.origin().expect("an accepted template has an origin");
                let host = origin.strip_prefix("https://").expect("https only");
                prop_assert!(!host.is_empty());
                prop_assert!(host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')), "{origin}");
                prop_assert!(url.starts_with(&format!("{origin}/")), "{url} {origin}");
                for part in ["{z}", "{x}", "{y}"] {
                    prop_assert_eq!(url.matches(part).count(), 1);
                }
            }
        }

        #[test]
        fn areas_never_panic_and_stay_in_range(text in prop_oneof![
            "\\PC{0,40}",
            prop::collection::vec(prop_oneof![any::<f64>().prop_map(|v| v.to_string()), "-?[0-9]{1,4}(\\.[0-9]{0,8})?".prop_map(|s| s), Just("NaN".to_owned()), Just("inf".to_owned())], 0..6)
                .prop_map(|v| v.join(",")),
        ]) {
            if let Ok(area) = GeoArea::parse(&text) {
                prop_assert!((-90_000_000..=90_000_000).contains(&area.south) && area.south <= area.north && area.north <= 90_000_000);
                prop_assert!((-180_000_000..=180_000_000).contains(&area.west) && (-180_000_000..=180_000_000).contains(&area.east));
                // The six decimals the map sends back parse to the same area.
                let (s, w, n, e) = area.degrees();
                prop_assert_eq!(GeoArea::parse(&format!("{s:.6},{w:.6},{n:.6},{e:.6}")).unwrap(), area);
            }
        }
    }
}
