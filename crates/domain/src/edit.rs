//! Edit recipes (EDIT-01): a versioned, deterministic description of a
//! non-destructive edit. The original is never changed; a recipe is applied to
//! decoded pixels when a preview or an export is rendered.
//!
//! All slider values are plain numbers with a neutral value of 0, so that a
//! missing field and a reset control mean the same thing. Units:
//!
//! * `exposure`: exposure value (EV), −5 … +5; +1 doubles the light.
//! * other light, colour and detail sliders: −100 … +100 (or 0 … 100 where only
//!   one direction makes sense), a percentage of the strongest effect.
//! * `straighten`: degrees, −45 … +45, counter-clockwise positive.
//! * `crop`: normalised coordinates (0 … 1) of the frame after rotation,
//!   flips and straightening, so it stays valid at any resolution.
//! * curve points: input and output 0 … 1 on the display (sRGB) scale.
//! * `video`: trim times in milliseconds of the original's timeline (VID-01.2).
//!   Videos use only `video`, quarter turns and flips; the other parts are for
//!   photos and stay neutral for videos (checked where the medium is known).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The recipe format this build writes and understands.
pub const RECIPE_VERSION: u32 = 1;
/// Most points in one curve.
pub const MAX_CURVE_POINTS: usize = 16;
/// Shortest clip a trim may leave, in milliseconds.
pub const MIN_CLIP_MS: u64 = 100;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EditRecipe {
    /// Format version; see [`RECIPE_VERSION`].
    pub version: u32,
    #[serde(default)]
    pub geometry: Geometry,
    #[serde(default)]
    pub light: Light,
    #[serde(default)]
    pub color: Color,
    #[serde(default)]
    pub curves: Curves,
    #[serde(default)]
    pub detail: Detail,
    /// Video edits; absent (and not written) for photos.
    #[serde(default, skip_serializing_if = "VideoEdit::is_neutral")]
    pub video: VideoEdit,
}

impl Default for EditRecipe {
    fn default() -> Self {
        Self {
            version: RECIPE_VERSION,
            geometry: Geometry::default(),
            light: Light::default(),
            color: Color::default(),
            curves: Curves::default(),
            detail: Detail::default(),
            video: VideoEdit::default(),
        }
    }
}

/// Edits that only videos have (VID-01.2).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, default)]
pub struct VideoEdit {
    /// The clip starts here (milliseconds from the start of the original).
    pub trim_start_ms: u64,
    /// The clip ends here; `None` keeps the end of the original.
    pub trim_end_ms: Option<u64>,
    /// Leave the sound out.
    pub mute: bool,
}

impl VideoEdit {
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Geometry {
    /// Clockwise quarter turns, 0 … 3.
    pub quarter_turns: u8,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    /// Degrees, −45 … +45; the result is cropped to the largest upright
    /// rectangle of the original aspect ratio, so no empty corners appear.
    pub straighten: f32,
    pub crop: Option<CropRect>,
}

/// A rectangle in normalised coordinates (0 … 1) of the straightened frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CropRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Light {
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Color {
    /// Warmer (+) or cooler (−).
    pub temperature: f32,
    /// Magenta (+) or green (−).
    pub tint: f32,
    pub saturation: f32,
    /// Saturation that spares already saturated colours.
    pub vibrance: f32,
    pub black_and_white: bool,
}

/// Tone curves; an empty list is the identity. The end points (0,0) and (1,1)
/// apply unless points at x = 0 or x = 1 replace them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Curves {
    pub master: Vec<CurvePoint>,
    pub red: Vec<CurvePoint>,
    pub green: Vec<CurvePoint>,
    pub blue: Vec<CurvePoint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Detail {
    /// 0 … 100.
    pub sharpen: f32,
    /// 0 … 100.
    pub noise_reduction: f32,
    /// −100 (dark corners) … +100 (light corners).
    pub vignette: f32,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RecipeError {
    #[error("recipe version {0} is not supported (this build reads version {RECIPE_VERSION})")]
    Version(u32),
    #[error("{field} must be between {min} and {max}")]
    Range { field: &'static str, min: f32, max: f32 },
    #[error("quarter_turns must be between 0 and 3")]
    QuarterTurns,
    #[error("the crop must lie inside the picture and be larger than 1 % on each side")]
    Crop,
    #[error("curve {0}: at most {MAX_CURVE_POINTS} points with increasing x between 0 and 1")]
    Curve(&'static str),
    #[error("the trimmed clip must end at least {MIN_CLIP_MS} ms after it starts")]
    Trim,
}

impl EditRecipe {
    /// Checks every value against its documented range. Non-finite numbers are
    /// out of range.
    pub fn validate(&self) -> Result<(), RecipeError> {
        if self.version != RECIPE_VERSION {
            return Err(RecipeError::Version(self.version));
        }
        let g = &self.geometry;
        if g.quarter_turns > 3 {
            return Err(RecipeError::QuarterTurns);
        }
        range("geometry.straighten", g.straighten, -45.0, 45.0)?;
        if let Some(c) = g.crop {
            let ok = [c.x, c.y, c.width, c.height].iter().all(|v| v.is_finite())
                && c.x >= 0.0
                && c.y >= 0.0
                && c.width >= 0.01
                && c.height >= 0.01
                && c.x + c.width <= 1.0 + 1e-4
                && c.y + c.height <= 1.0 + 1e-4;
            if !ok {
                return Err(RecipeError::Crop);
            }
        }
        let l = &self.light;
        range("light.exposure", l.exposure, -5.0, 5.0)?;
        for (field, v) in [
            ("light.contrast", l.contrast),
            ("light.highlights", l.highlights),
            ("light.shadows", l.shadows),
            ("light.whites", l.whites),
            ("light.blacks", l.blacks),
            ("color.temperature", self.color.temperature),
            ("color.tint", self.color.tint),
            ("color.saturation", self.color.saturation),
            ("color.vibrance", self.color.vibrance),
            ("detail.vignette", self.detail.vignette),
        ] {
            range(field, v, -100.0, 100.0)?;
        }
        range("detail.sharpen", self.detail.sharpen, 0.0, 100.0)?;
        range("detail.noise_reduction", self.detail.noise_reduction, 0.0, 100.0)?;
        for (name, points) in [
            ("master", &self.curves.master),
            ("red", &self.curves.red),
            ("green", &self.curves.green),
            ("blue", &self.curves.blue),
        ] {
            let ok = points.len() <= MAX_CURVE_POINTS
                && points.iter().all(|p| {
                    p.x.is_finite() && p.y.is_finite() && (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y)
                })
                && points.windows(2).all(|w| w[0].x < w[1].x);
            if !ok {
                return Err(RecipeError::Curve(name));
            }
        }
        let v = &self.video;
        if v.trim_end_ms
            .is_some_and(|end| end < v.trim_start_ms.saturating_add(MIN_CLIP_MS))
        {
            return Err(RecipeError::Trim);
        }
        Ok(())
    }

    /// True when only the parts a video can use are set: trim, sound, quarter
    /// turns and flips.
    pub fn fits_video(&self) -> bool {
        let neutral = Self::default();
        let g = &self.geometry;
        g.straighten == 0.0
            && g.crop.is_none()
            && self.light == neutral.light
            && self.color == neutral.color
            && self.detail == neutral.detail
            && self.curves == neutral.curves
    }

    /// True when the recipe changes nothing (the "edited" criterion).
    pub fn is_identity(&self) -> bool {
        let neutral = Self::default();
        self.geometry == neutral.geometry
            && self.video.is_neutral()
            && self.light == neutral.light
            && self.color == neutral.color
            && self.detail == neutral.detail
            && [
                &self.curves.master,
                &self.curves.red,
                &self.curves.green,
                &self.curves.blue,
            ]
            .iter()
            .all(|c| c.iter().all(|p| p.x == p.y))
    }
}

fn range(field: &'static str, value: f32, min: f32, max: f32) -> Result<(), RecipeError> {
    if value.is_finite() && (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(RecipeError::Range { field, min, max })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_recipe_is_the_identity_and_valid() {
        let recipe: EditRecipe = serde_json::from_str(r#"{"version":1}"#).unwrap();
        assert_eq!(recipe, EditRecipe::default());
        assert!(recipe.is_identity());
        recipe.validate().unwrap();
    }

    #[test]
    fn values_outside_their_range_are_refused() {
        let mut r = EditRecipe::default();
        r.light.exposure = 5.5;
        assert!(matches!(
            r.validate(),
            Err(RecipeError::Range {
                field: "light.exposure",
                ..
            })
        ));
        r.light.exposure = f32::NAN;
        assert!(r.validate().is_err());

        let mut r = EditRecipe::default();
        r.geometry.crop = Some(CropRect {
            x: 0.5,
            y: 0.0,
            width: 0.6,
            height: 1.0,
        });
        assert_eq!(r.validate(), Err(RecipeError::Crop));

        let mut r = EditRecipe::default();
        r.curves.red = vec![CurvePoint { x: 0.5, y: 0.2 }, CurvePoint { x: 0.5, y: 0.8 }];
        assert_eq!(r.validate(), Err(RecipeError::Curve("red")));

        let r = EditRecipe {
            version: 2,
            ..EditRecipe::default()
        };
        assert_eq!(r.validate(), Err(RecipeError::Version(2)));
    }

    #[test]
    fn unknown_fields_are_refused_rather_than_dropped() {
        assert!(serde_json::from_str::<EditRecipe>(r#"{"version":1,"light":{"glow":3}}"#).is_err());
    }

    #[test]
    fn identity_curve_points_keep_a_recipe_unedited() {
        let mut r = EditRecipe::default();
        r.curves.master = vec![CurvePoint { x: 0.5, y: 0.5 }];
        assert!(r.is_identity());
        r.color.black_and_white = true;
        assert!(!r.is_identity());
    }

    #[test]
    fn video_edits_are_checked_and_not_written_for_photos() {
        let photo = serde_json::to_string(&EditRecipe::default()).unwrap();
        assert!(!photo.contains("video"), "{photo}");
        let mut r = EditRecipe::default();
        r.video.trim_start_ms = 500;
        assert!(!r.is_identity());
        r.validate().unwrap();
        r.video.trim_end_ms = Some(550);
        assert_eq!(r.validate(), Err(RecipeError::Trim));
        r.video.trim_end_ms = Some(600);
        r.validate().unwrap();
        let back: EditRecipe = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
        assert!(r.fits_video());
        r.geometry.quarter_turns = 1;
        r.geometry.flip_horizontal = true;
        assert!(r.fits_video());
        r.light.exposure = 0.5;
        assert!(!r.fits_video());
        let muted: EditRecipe = serde_json::from_str(r#"{"version":1,"video":{"mute":true}}"#).unwrap();
        assert!(!muted.is_identity());
        assert!(serde_json::from_str::<EditRecipe>(r#"{"version":1,"video":{"speed":2}}"#).is_err());
    }
}
