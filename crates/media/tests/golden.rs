//! Golden tests of the edit pipeline (EDIT-01, M2 gate "preview/render golden
//! tests"): fixed recipes on a synthetic picture, compared with committed
//! 8-bit results. A sample may differ by one step, which absorbs differences
//! of `powf`/`exp` between platforms.
//!
//! After a deliberate change of the pipeline, regenerate with
//! `IMGSTOW_UPDATE_GOLDEN=1 cargo test -p imgstow-media --test golden` and
//! look at the new files (any PPM viewer) before committing them.

use imgstow_domain::edit::{CropRect, CurvePoint, EditRecipe};
use imgstow_media::edit::apply;
use imgstow_media::ppm::Image;
use std::path::PathBuf;

/// 48×32: horizontal grey ramp at the top, hue ramp in the middle, colour
/// patches and a sharp edge at the bottom.
fn test_picture() -> Image {
    let (w, h) = (48, 32);
    let mut img = Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let t = x as f32 / (w - 1) as f32;
            let rgb = match y {
                0..=9 => [t; 3],
                10..=19 => {
                    let hue = t * 6.0;
                    let f = |n: f32| {
                        (1.0 - ((hue + n) % 6.0 - 3.0).abs().clamp(0.0, 1.0).mul_add(-1.0, 1.0)).clamp(0.1, 0.9)
                    };
                    [f(0.0), f(4.0), f(2.0)]
                }
                _ => match x / 12 {
                    0 => [0.8, 0.6, 0.5],
                    1 => [0.3, 0.5, 0.2],
                    2 => [0.2, 0.3, 0.7],
                    _ => {
                        if x % 2 == 0 {
                            [0.9; 3]
                        } else {
                            [0.1; 3]
                        }
                    }
                },
            };
            img.set(x, y, rgb);
        }
    }
    img
}

fn cases() -> Vec<(&'static str, EditRecipe)> {
    let base = EditRecipe::default;
    let mut out = vec![("identity", base())];
    let mut r = base();
    r.geometry.quarter_turns = 1;
    r.geometry.flip_horizontal = true;
    r.geometry.straighten = 7.5;
    r.geometry.crop = Some(CropRect {
        x: 0.1,
        y: 0.2,
        width: 0.7,
        height: 0.6,
    });
    out.push(("geometry", r));
    let mut r = base();
    r.light.exposure = 0.7;
    r.light.contrast = 35.0;
    r.light.highlights = -60.0;
    r.light.shadows = 45.0;
    r.light.whites = 10.0;
    r.light.blacks = -20.0;
    out.push(("light", r));
    let mut r = base();
    r.color.temperature = 40.0;
    r.color.tint = -25.0;
    r.color.saturation = 30.0;
    r.color.vibrance = 50.0;
    out.push(("colour", r));
    let mut r = base();
    r.color.black_and_white = true;
    r.light.contrast = 20.0;
    out.push(("black-and-white", r));
    let mut r = base();
    r.curves.master = vec![CurvePoint { x: 0.25, y: 0.18 }, CurvePoint { x: 0.75, y: 0.84 }];
    r.curves.blue = vec![CurvePoint { x: 0.5, y: 0.6 }];
    out.push(("curves", r));
    let mut r = base();
    r.detail.sharpen = 70.0;
    r.detail.noise_reduction = 40.0;
    r.detail.vignette = -50.0;
    out.push(("detail", r));
    out
}

#[test]
fn edit_results_match_the_golden_files() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let update = std::env::var_os("IMGSTOW_UPDATE_GOLDEN").is_some();
    let picture = test_picture();
    let mut failures = Vec::new();
    for (name, recipe) in cases() {
        recipe.validate().unwrap();
        let result = apply(picture.clone(), &recipe);
        let path = dir.join(format!("{name}.ppm"));
        if update {
            std::fs::write(&path, result.to_ppm8()).unwrap();
            continue;
        }
        let golden = Image::from_ppm(&std::fs::read(&path).unwrap(), 1 << 20).unwrap();
        if (golden.width, golden.height) != (result.width, result.height) {
            failures.push(format!(
                "{name}: size {}×{} instead of {}×{}",
                result.width, result.height, golden.width, golden.height
            ));
            continue;
        }
        let worst = golden
            .to_u8()
            .iter()
            .zip(result.to_u8())
            .map(|(a, b)| a.abs_diff(b))
            .max()
            .unwrap_or(0);
        if worst > 1 {
            failures.push(format!("{name}: a sample differs by {worst} steps"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_identity_golden_file_is_the_test_picture() {
    // Guards the golden set itself: rendering nothing must give the input.
    let picture = test_picture();
    assert_eq!(apply(picture.clone(), &EditRecipe::default()).to_u8(), picture.to_u8());
}
