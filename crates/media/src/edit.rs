//! The edit pipeline (EDIT-01, ADR 0033): applies an [`EditRecipe`] to decoded
//! pixels. Pure Rust, no I/O, deterministic; the same code renders the
//! interactive preview and the export, so both show the same result.
//!
//! Order (fixed, part of recipe version 1):
//!
//! 1. Geometry: quarter turns, flips (in the turned frame), straightening with
//!    an automatic crop to the largest upright rectangle of the same aspect
//!    ratio, then the crop.
//! 2. White balance and exposure on linear light.
//! 3. Tone on the display scale: black and white points, shadows,
//!    highlights, contrast, then the master curve and the channel curves
//!    (one look-up table per channel).
//! 4. Colour: saturation, vibrance, black and white (Rec. 709 luma).
//! 5. Detail: noise reduction, sharpening, vignette. Radii scale with the
//!    image size, so a 2048 px preview looks like the full-size export.

use crate::ppm::Image;
use imgstow_domain::edit::{CurvePoint, EditRecipe};

/// Image size (longer edge) at which detail radii are defined.
const REFERENCE_EDGE: f32 = 2048.0;
/// Entries of the tone look-up tables.
const LUT_SIZE: usize = 4096;

/// Applies `recipe` to `image`. The recipe must be valid
/// ([`EditRecipe::validate`]).
pub fn apply(image: Image, recipe: &EditRecipe) -> Image {
    let mut image = geometry(image, recipe);
    white_balance_and_exposure(&mut image, recipe);
    tone(&mut image, recipe);
    colour(&mut image, recipe);
    detail(&mut image, recipe);
    image
}

/// Shrinks the image so its longer edge is at most `max_edge`, averaging the
/// source area under each target pixel (exact for any factor, no aliasing).
/// Smaller images are returned unchanged; nothing is enlarged.
pub fn shrink_to(image: Image, max_edge: usize) -> Image {
    let long = image.width.max(image.height);
    if max_edge == 0 || long <= max_edge {
        return image;
    }
    let scale = max_edge as f64 / long as f64;
    let width = ((image.width as f64 * scale).round() as usize).max(1);
    let height = ((image.height as f64 * scale).round() as usize).max(1);
    let horizontal = area_pass(&image, width, true);
    area_pass(&horizontal, height, false)
}

/// One axis of an area-average resize to `size` samples.
fn area_pass(src: &Image, size: usize, horizontal: bool) -> Image {
    let (src_len, other) = if horizontal {
        (src.width, src.height)
    } else {
        (src.height, src.width)
    };
    let (w, h) = if horizontal {
        (size, src.height)
    } else {
        (src.width, size)
    };
    let mut out = Image::new(w, h);
    let ratio = src_len as f64 / size as f64;
    // Weights per target sample: (first source index, weights).
    let spans: Vec<(usize, Vec<f32>)> = (0..size)
        .map(|i| {
            let start = i as f64 * ratio;
            let end = start + ratio;
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(src_len);
            let weights = (first..last)
                .map(|j| ((end.min(j as f64 + 1.0) - start.max(j as f64)) / ratio) as f32)
                .collect();
            (first, weights)
        })
        .collect();
    for o in 0..other {
        for (i, (first, weights)) in spans.iter().enumerate() {
            let mut acc = [0.0f32; 3];
            for (k, weight) in weights.iter().enumerate() {
                let p = if horizontal {
                    src.pixel(first + k, o)
                } else {
                    src.pixel(o, first + k)
                };
                for c in 0..3 {
                    acc[c] += p[c] * weight;
                }
            }
            if horizontal {
                out.set(i, o, acc);
            } else {
                out.set(o, i, acc);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- geometry

fn geometry(mut image: Image, recipe: &EditRecipe) -> Image {
    let g = &recipe.geometry;
    for _ in 0..g.quarter_turns {
        image = turn_clockwise(&image);
    }
    if g.flip_horizontal {
        image = remap(&image, image.width, image.height, |x, y, w, _| (w - 1 - x, y));
    }
    if g.flip_vertical {
        image = remap(&image, image.width, image.height, |x, y, _, h| (x, h - 1 - y));
    }
    if g.straighten != 0.0 {
        image = straighten(&image, g.straighten);
    }
    if let Some(c) = g.crop {
        let (w, h) = (image.width as f32, image.height as f32);
        let x0 = ((c.x * w).round() as usize).min(image.width - 1);
        let y0 = ((c.y * h).round() as usize).min(image.height - 1);
        let x1 = (((c.x + c.width) * w).round() as usize).clamp(x0 + 1, image.width);
        let y1 = (((c.y + c.height) * h).round() as usize).clamp(y0 + 1, image.height);
        image = remap(&image, x1 - x0, y1 - y0, |x, y, _, _| (x + x0, y + y0));
    }
    image
}

/// Builds a `width`×`height` image whose pixel (x, y) is the source pixel
/// `source(x, y, src_width, src_height)`.
fn remap(
    src: &Image,
    width: usize,
    height: usize,
    source: impl Fn(usize, usize, usize, usize) -> (usize, usize),
) -> Image {
    let mut out = Image::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let (sx, sy) = source(x, y, src.width, src.height);
            out.set(x, y, src.pixel(sx, sy));
        }
    }
    out
}

fn turn_clockwise(src: &Image) -> Image {
    // Output (x, y) shows source (y, h-1-x).
    remap(src, src.height, src.width, |x, y, _, h| (y, h - 1 - x))
}

/// Rotates counter-clockwise by `degrees` (bilinear) and crops to the largest
/// centred rectangle of the original aspect ratio that has no empty corners.
fn straighten(src: &Image, degrees: f32) -> Image {
    let theta = degrees.to_radians();
    let (sin, cos) = (theta.sin(), theta.cos());
    let (w, h) = (src.width as f32, src.height as f32);
    let (s_abs, c_abs) = (sin.abs(), cos.abs());
    let scale = (w / (w * c_abs + h * s_abs)).min(h / (w * s_abs + h * c_abs));
    let out_w = ((w * scale).round() as usize).max(1);
    let out_h = ((h * scale).round() as usize).max(1);
    let mut out = Image::new(out_w, out_h);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let (ox, oy) = (out_w as f32 / 2.0, out_h as f32 / 2.0);
    for y in 0..out_h {
        for x in 0..out_w {
            let dx = x as f32 + 0.5 - ox;
            let dy = y as f32 + 0.5 - oy;
            // Inverse of a counter-clockwise turn on a y-down grid.
            let sx = dx * cos - dy * sin + cx - 0.5;
            let sy = dx * sin + dy * cos + cy - 0.5;
            out.set(x, y, bilinear(src, sx, sy));
        }
    }
    out
}

fn bilinear(src: &Image, x: f32, y: f32) -> [f32; 3] {
    let max_x = (src.width - 1) as f32;
    let max_y = (src.height - 1) as f32;
    let x = x.clamp(0.0, max_x);
    let y = y.clamp(0.0, max_y);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(src.width - 1), (y0 + 1).min(src.height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (a, b, c, d) = (
        src.pixel(x0, y0),
        src.pixel(x1, y0),
        src.pixel(x0, y1),
        src.pixel(x1, y1),
    );
    std::array::from_fn(|i| {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bottom = c[i] + (d[i] - c[i]) * fx;
        top + (bottom - top) * fy
    })
}

// ------------------------------------------------- white balance, exposure

pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Channel gains for temperature and tint, normalised so that neutral grey
/// keeps its luminance.
fn white_balance_gains(temperature: f32, tint: f32) -> [f32; 3] {
    let t = temperature / 100.0;
    let m = tint / 100.0;
    let gains = [2f32.powf(0.4 * t), 2f32.powf(-0.3 * m), 2f32.powf(-0.4 * t)];
    let luma = 0.2126 * gains[0] + 0.7152 * gains[1] + 0.0722 * gains[2];
    gains.map(|g| g / luma)
}

fn white_balance_and_exposure(image: &mut Image, recipe: &EditRecipe) {
    let (l, c) = (&recipe.light, &recipe.color);
    if l.exposure == 0.0 && c.temperature == 0.0 && c.tint == 0.0 {
        return;
    }
    let factor = 2f32.powf(l.exposure);
    let gains = white_balance_gains(c.temperature, c.tint).map(|g| g * factor);
    for px in image.data.as_chunks_mut::<3>().0.iter_mut() {
        for (v, g) in px.iter_mut().zip(gains) {
            *v = linear_to_srgb(srgb_to_linear(*v) * g).clamp(0.0, 1.0);
        }
    }
}

// --------------------------------------------------------------------- tone

/// The tone curve of the light sliders on the display scale (0 … 1).
fn tone_curve(recipe: &EditRecipe, v: f32) -> f32 {
    let l = &recipe.light;
    let (blacks, whites) = (l.blacks / 100.0, l.whites / 100.0);
    let black_point = -0.15 * blacks;
    let white_point = 1.0 - 0.15 * whites;
    let mut v = ((v - black_point) / (white_point - black_point)).clamp(0.0, 1.0);
    let (shadows, highlights) = (l.shadows / 100.0, l.highlights / 100.0);
    // Smooth masks: peak shift ≈ 0.22 at a third (shadows) and two thirds
    // (highlights) of the range, nothing at black and white.
    v += 1.5 * shadows * v * (1.0 - v) * (1.0 - v);
    v += 1.5 * highlights * v * v * (1.0 - v);
    v = v.clamp(0.0, 1.0);
    // S-curve through mid grey: slope 1 + contrast at 0.5, monotonic.
    let contrast = l.contrast / 100.0;
    v -= contrast * (std::f32::consts::TAU * v).sin() / std::f32::consts::TAU;
    v.clamp(0.0, 1.0)
}

/// Monotone cubic interpolation (Fritsch–Carlson) through the points, with
/// (0,0) and (1,1) added unless the curve has points at the ends.
pub fn curve(points: &[CurvePoint]) -> impl Fn(f32) -> f32 + use<> {
    let mut p: Vec<(f32, f32)> = points.iter().map(|p| (p.x, p.y)).collect();
    if p.first().is_none_or(|f| f.0 > 0.0) {
        p.insert(0, (0.0, 0.0));
    }
    if p.last().is_none_or(|l| l.0 < 1.0) {
        p.push((1.0, 1.0));
    }
    let n = p.len();
    let slopes: Vec<f32> = p.windows(2).map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0)).collect();
    let mut tangents = vec![0.0f32; n];
    tangents[0] = slopes[0];
    tangents[n - 1] = slopes[n - 2];
    for i in 1..n - 1 {
        tangents[i] = if slopes[i - 1] * slopes[i] <= 0.0 {
            0.0
        } else {
            (slopes[i - 1] + slopes[i]) / 2.0
        };
    }
    for i in 0..n - 1 {
        if slopes[i] == 0.0 {
            tangents[i] = 0.0;
            tangents[i + 1] = 0.0;
            continue;
        }
        let (a, b) = (tangents[i] / slopes[i], tangents[i + 1] / slopes[i]);
        let s = a * a + b * b;
        if s > 9.0 {
            let t = 3.0 / s.sqrt();
            tangents[i] = t * a * slopes[i];
            tangents[i + 1] = t * b * slopes[i];
        }
    }
    move |x: f32| {
        let x = x.clamp(0.0, 1.0);
        let i = p.partition_point(|q| q.0 <= x).clamp(1, n - 1) - 1;
        let (x0, y0) = p[i];
        let (x1, y1) = p[i + 1];
        let h = x1 - x0;
        let t = (x - x0) / h;
        let (t2, t3) = (t * t, t * t * t);
        let y = (2.0 * t3 - 3.0 * t2 + 1.0) * y0
            + (t3 - 2.0 * t2 + t) * h * tangents[i]
            + (-2.0 * t3 + 3.0 * t2) * y1
            + (t3 - t2) * h * tangents[i + 1];
        y.clamp(0.0, 1.0)
    }
}

fn tone(image: &mut Image, recipe: &EditRecipe) {
    let l = &recipe.light;
    let c = &recipe.curves;
    let light_neutral =
        l.contrast == 0.0 && l.highlights == 0.0 && l.shadows == 0.0 && l.whites == 0.0 && l.blacks == 0.0;
    if light_neutral && c.master.is_empty() && c.red.is_empty() && c.green.is_empty() && c.blue.is_empty() {
        return;
    }
    let master = curve(&c.master);
    let channels = [curve(&c.red), curve(&c.green), curve(&c.blue)];
    let luts: Vec<Vec<f32>> = channels
        .iter()
        .map(|channel| {
            (0..=LUT_SIZE)
                .map(|i| {
                    let v = i as f32 / LUT_SIZE as f32;
                    channel(master(tone_curve(recipe, v)))
                })
                .collect()
        })
        .collect();
    for px in image.data.as_chunks_mut::<3>().0.iter_mut() {
        for (v, lut) in px.iter_mut().zip(&luts) {
            let pos = v.clamp(0.0, 1.0) * LUT_SIZE as f32;
            let i = (pos as usize).min(LUT_SIZE - 1);
            let f = pos - i as f32;
            *v = lut[i] + (lut[i + 1] - lut[i]) * f;
        }
    }
}

// ------------------------------------------------------------------- colour

fn luma(px: &[f32]) -> f32 {
    0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2]
}

fn colour(image: &mut Image, recipe: &EditRecipe) {
    let c = &recipe.color;
    if c.saturation == 0.0 && c.vibrance == 0.0 && !c.black_and_white {
        return;
    }
    let saturation = 1.0 + c.saturation / 100.0;
    let vibrance = c.vibrance / 100.0;
    for px in image.data.as_chunks_mut::<3>().0.iter_mut() {
        let y = luma(px);
        if c.black_and_white {
            px.fill(y.clamp(0.0, 1.0));
            continue;
        }
        let max = px[0].max(px[1]).max(px[2]);
        let min = px[0].min(px[1]).min(px[2]);
        // Vibrance acts most on muted colours.
        let factor = saturation * (1.0 + vibrance * (1.0 - (max - min)));
        for v in px.iter_mut() {
            *v = (y + (*v - y) * factor).clamp(0.0, 1.0);
        }
    }
}

// ------------------------------------------------------------------- detail

fn detail(image: &mut Image, recipe: &EditRecipe) {
    let d = &recipe.detail;
    let scale = image.width.max(image.height) as f32 / REFERENCE_EDGE;
    if d.noise_reduction > 0.0 {
        let sigma = (2.0 * d.noise_reduction / 100.0 * scale).max(0.3);
        let blurred = gaussian(image, sigma);
        // Edge-aware blend: flat areas take the blur, edges keep their detail.
        let threshold = 0.02 + 0.08 * d.noise_reduction / 100.0;
        for (px, bl) in image
            .data
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(blurred.data.as_chunks::<3>().0.iter())
        {
            let diff = (luma(px) - luma(bl)).abs() / threshold;
            let weight = (-diff * diff).exp();
            for (v, b) in px.iter_mut().zip(bl) {
                *v += (b - *v) * weight;
            }
        }
    }
    if d.sharpen > 0.0 {
        let sigma = (1.0 * scale).max(0.5);
        let blurred = gaussian(image, sigma);
        let amount = 1.5 * d.sharpen / 100.0;
        for (v, b) in image.data.iter_mut().zip(&blurred.data) {
            *v = (*v + (*v - b) * amount).clamp(0.0, 1.0);
        }
    }
    if d.vignette != 0.0 {
        let strength = 0.7 * d.vignette / 100.0;
        let (cx, cy) = (image.width as f32 / 2.0, image.height as f32 / 2.0);
        let corner = (cx * cx + cy * cy).sqrt();
        for y in 0..image.height {
            for x in 0..image.width {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                let r = (dx * dx + dy * dy).sqrt() / corner;
                let t = ((r - 0.3) / 0.7).clamp(0.0, 1.0);
                let mask = t * t * (3.0 - 2.0 * t);
                let px = image.pixel(x, y);
                let out = px.map(|v| {
                    if strength < 0.0 {
                        v * (1.0 + strength * mask)
                    } else {
                        v + (1.0 - v) * strength * mask
                    }
                });
                image.set(x, y, out);
            }
        }
    }
}

/// Separable Gaussian blur with edge pixels repeated.
fn gaussian(src: &Image, sigma: f32) -> Image {
    let radius = (3.0 * sigma).ceil() as isize;
    let kernel: Vec<f32> = (-radius..=radius)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = kernel.iter().sum();
    let kernel: Vec<f32> = kernel.iter().map(|k| k / sum).collect();
    let pass = |src: &Image, horizontal: bool| {
        let mut out = Image::new(src.width, src.height);
        let (w, h) = (src.width as isize, src.height as isize);
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0f32; 3];
                for (k, weight) in kernel.iter().enumerate() {
                    let o = k as isize - radius;
                    let (sx, sy) = if horizontal {
                        ((x + o).clamp(0, w - 1), y)
                    } else {
                        (x, (y + o).clamp(0, h - 1))
                    };
                    let p = src.pixel(sx as usize, sy as usize);
                    for i in 0..3 {
                        acc[i] += p[i] * weight;
                    }
                }
                out.set(x as usize, y as usize, acc);
            }
        }
        out
    };
    pass(&pass(src, true), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use imgstow_domain::edit::CropRect;

    fn gradient(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                img.set(x, y, [x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32, 0.5]);
            }
        }
        img
    }

    #[test]
    fn shrinking_averages_areas_and_never_enlarges() {
        let mut img = Image::new(4, 2);
        for x in 0..4 {
            for y in 0..2 {
                img.set(x, y, if x % 2 == 0 { [1.0; 3] } else { [0.0; 3] });
            }
        }
        let half = shrink_to(img.clone(), 2);
        assert_eq!((half.width, half.height), (2, 1));
        assert!(half.data.iter().all(|v| (v - 0.5).abs() < 1e-6));
        // A factor that is not an integer keeps the mean.
        let third = shrink_to(gradient(30, 9), 7);
        assert_eq!((third.width, third.height), (7, 2));
        let mean = |i: &Image| i.data.iter().sum::<f32>() / i.data.len() as f32;
        assert!((mean(&third) - mean(&gradient(30, 9))).abs() < 0.01);
        assert_eq!(shrink_to(img.clone(), 10), img);
    }

    #[test]
    fn the_identity_recipe_returns_the_input_exactly() {
        let img = gradient(17, 9);
        assert_eq!(apply(img.clone(), &EditRecipe::default()), img);
    }

    #[test]
    fn four_quarter_turns_and_two_flips_cancel_out() {
        let img = gradient(5, 3);
        let mut once = EditRecipe::default();
        once.geometry.quarter_turns = 1;
        let mut turned = apply(img.clone(), &once);
        assert_eq!((turned.width, turned.height), (3, 5));
        // Clockwise: the old bottom-left corner is now top-left.
        assert_eq!(turned.pixel(0, 0), img.pixel(0, 2));
        for _ in 0..3 {
            turned = apply(turned, &once);
        }
        assert_eq!(turned, img);

        let mut flips = EditRecipe::default();
        flips.geometry.flip_horizontal = true;
        flips.geometry.flip_vertical = true;
        let flipped = apply(img.clone(), &flips);
        assert_eq!(flipped.pixel(0, 0), img.pixel(4, 2));
        assert_eq!(apply(flipped, &flips), img);
    }

    #[test]
    fn crops_are_normalised_and_straightening_leaves_no_empty_corners() {
        let img = gradient(200, 100);
        let mut r = EditRecipe::default();
        r.geometry.crop = Some(CropRect {
            x: 0.25,
            y: 0.5,
            width: 0.5,
            height: 0.5,
        });
        let out = apply(img.clone(), &r);
        assert_eq!((out.width, out.height), (100, 50));
        assert_eq!(out.pixel(0, 0), img.pixel(50, 50));

        let mut r = EditRecipe::default();
        r.geometry.straighten = 10.0;
        let out = apply(img, &r);
        // Same aspect ratio, smaller, and every corner holds picture content
        // (blue is 0.5 everywhere in the source; clamped samples would still
        // be 0.5, so check the gradient instead: corners are not extremes).
        assert!((out.width as f32 / out.height as f32 - 2.0).abs() < 0.05);
        assert!(out.width < 200);
        let tl = out.pixel(0, 0);
        assert!(tl[0] > 0.0 && tl[1] > 0.0);
    }

    #[test]
    fn exposure_doubles_linear_light() {
        let mut img = Image::new(1, 1);
        img.set(0, 0, [linear_to_srgb(0.2); 3]);
        let mut r = EditRecipe::default();
        r.light.exposure = 1.0;
        let out = apply(img, &r);
        assert!((srgb_to_linear(out.pixel(0, 0)[0]) - 0.4).abs() < 1e-4);
    }

    #[test]
    fn white_balance_keeps_grey_luminance_and_shifts_hue() {
        let g = white_balance_gains(50.0, 0.0);
        assert!(g[0] > 1.0 && g[2] < 1.0);
        assert!((0.2126 * g[0] + 0.7152 * g[1] + 0.0722 * g[2] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn tone_sliders_move_in_their_direction_and_keep_the_ends() {
        let mut r = EditRecipe::default();
        for (set, probe, up) in [
            (&mut |r: &mut EditRecipe| r.light.shadows = 60.0, 0.25f32, true),
            (&mut |r: &mut EditRecipe| r.light.highlights = -60.0, 0.8, false),
            (&mut |r: &mut EditRecipe| r.light.contrast = 50.0, 0.25, false),
            (&mut |r: &mut EditRecipe| r.light.blacks = 50.0, 0.1, true),
            (&mut |r: &mut EditRecipe| r.light.whites = 50.0, 0.9, true),
        ] as [(&mut dyn FnMut(&mut EditRecipe), f32, bool); 5]
        {
            r = EditRecipe::default();
            set(&mut r);
            let v = tone_curve(&r, probe);
            assert_eq!(v > probe, up, "{r:?}");
            assert!(tone_curve(&r, 0.0) <= 0.2 && tone_curve(&r, 1.0) >= 0.8);
        }
        r.light.contrast = 100.0;
        // Monotonic even at full contrast.
        let samples: Vec<f32> = (0..=100).map(|i| tone_curve(&r, i as f32 / 100.0)).collect();
        assert!(samples.windows(2).all(|w| w[1] >= w[0]));
    }

    #[test]
    fn curves_pass_through_their_points_and_stay_monotonic() {
        let f = curve(&[CurvePoint { x: 0.25, y: 0.15 }, CurvePoint { x: 0.75, y: 0.85 }]);
        assert!((f(0.25) - 0.15).abs() < 1e-6 && (f(0.75) - 0.85).abs() < 1e-6);
        assert_eq!(f(0.0), 0.0);
        assert_eq!(f(1.0), 1.0);
        let samples: Vec<f32> = (0..=200).map(|i| f(i as f32 / 200.0)).collect();
        assert!(samples.windows(2).all(|w| w[1] >= w[0] - 1e-6));
        assert!((curve(&[])(0.37) - 0.37).abs() < 1e-6);
    }

    #[test]
    fn black_and_white_removes_all_colour() {
        let mut r = EditRecipe::default();
        r.color.black_and_white = true;
        let out = apply(gradient(8, 8), &r);
        assert!(out.data.as_chunks::<3>().0.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
    }

    #[test]
    fn detail_effects_scale_with_the_image_size() {
        // A preview and a full-size render of the same picture match once the
        // full-size result is scaled down.
        let small = stripes(64);
        let large = stripes(256);
        let mut r = EditRecipe::default();
        r.detail.sharpen = 80.0;
        r.detail.noise_reduction = 40.0;
        r.detail.vignette = -60.0;
        let a = apply(small, &r);
        let b = shrink(&apply(large, &r), 4);
        let diff: f32 = a.data.iter().zip(&b.data).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.data.len() as f32;
        assert!(diff < 0.03, "mean difference {diff}");
    }

    fn stripes(size: usize) -> Image {
        let mut img = Image::new(size, size);
        for y in 0..size {
            for x in 0..size {
                let v = if (x * 8 / size).is_multiple_of(2) { 0.3 } else { 0.7 };
                img.set(x, y, [v, v * 0.8, 0.5]);
            }
        }
        img
    }

    fn shrink(src: &Image, f: usize) -> Image {
        let mut out = Image::new(src.width / f, src.height / f);
        for y in 0..out.height {
            for x in 0..out.width {
                let mut acc = [0.0; 3];
                for dy in 0..f {
                    for dx in 0..f {
                        let p = src.pixel(x * f + dx, y * f + dy);
                        for i in 0..3 {
                            acc[i] += p[i] / (f * f) as f32;
                        }
                    }
                }
                out.set(x, y, acc);
            }
        }
        out
    }
}
