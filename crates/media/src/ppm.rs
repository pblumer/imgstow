//! In-memory RGB images and the binary PPM format (P6) used to pass pixels
//! between the libvips subprocesses and the edit pipeline. PPM is trivial to
//! read and write, carries 8 or 16 bits per sample, and libvips reads and
//! writes it without extra libraries.

/// An RGB image with samples on the display (sRGB-encoded) scale 0 … 1,
/// interleaved row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl Image {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            data: vec![0.0; width * height * 3],
        }
    }

    pub fn pixel(&self, x: usize, y: usize) -> [f32; 3] {
        let i = (y * self.width + x) * 3;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }

    pub fn set(&mut self, x: usize, y: usize, rgb: [f32; 3]) {
        let i = (y * self.width + x) * 3;
        self.data[i..i + 3].copy_from_slice(&rgb);
    }

    /// Samples quantised to 8 bits, rounded to nearest.
    pub fn to_u8(&self) -> Vec<u8> {
        self.data.iter().map(|v| quantize(*v, 255.0) as u8).collect()
    }

    /// Binary PPM with 8 bits per sample.
    pub fn to_ppm8(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        out.extend(self.to_u8());
        out
    }

    /// Binary PPM with 16 bits per sample (big-endian, as PPM requires).
    pub fn to_ppm16(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n65535\n", self.width, self.height).into_bytes();
        out.reserve(self.data.len() * 2);
        for v in &self.data {
            out.extend((quantize(*v, 65535.0) as u16).to_be_bytes());
        }
        out
    }

    /// Reads a binary PPM (P6) with 8 or 16 bits per sample. Images with more
    /// than `max_pixels` pixels are refused before anything is allocated.
    pub fn from_ppm(bytes: &[u8], max_pixels: u64) -> Result<Self, String> {
        let mut pos = 0;
        let magic = token(bytes, &mut pos)?;
        if magic != b"P6" {
            return Err("not a binary RGB PPM".into());
        }
        let width = number(bytes, &mut pos)?;
        let height = number(bytes, &mut pos)?;
        let maxval = number(bytes, &mut pos)?;
        // Exactly one whitespace byte separates the header from the samples.
        pos += 1;
        if width == 0 || height == 0 || (width as u64) * (height as u64) > max_pixels {
            return Err(format!("image size {width}×{height} is out of range"));
        }
        if !(1..=65535).contains(&maxval) {
            return Err("invalid PPM sample range".into());
        }
        let wide = maxval > 255;
        let samples = width * height * 3;
        let need = samples * if wide { 2 } else { 1 };
        let body = bytes
            .get(pos..pos + need)
            .ok_or_else(|| "PPM data is shorter than its header says".to_string())?;
        let scale = 1.0 / maxval as f32;
        let data = if wide {
            body.as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_be_bytes([b[0], b[1]]) as f32 * scale)
                .collect()
        } else {
            body.iter().map(|b| *b as f32 * scale).collect()
        };
        Ok(Self { width, height, data })
    }
}

fn quantize(v: f32, max: f32) -> f32 {
    (v.clamp(0.0, 1.0) * max).round()
}

fn token<'a>(bytes: &'a [u8], pos: &mut usize) -> Result<&'a [u8], String> {
    loop {
        match bytes.get(*pos) {
            Some(b'#') => {
                while bytes.get(*pos).is_some_and(|b| *b != b'\n') {
                    *pos += 1;
                }
            }
            Some(b) if b.is_ascii_whitespace() => *pos += 1,
            Some(_) => break,
            None => return Err("PPM header is incomplete".into()),
        }
    }
    let start = *pos;
    while bytes.get(*pos).is_some_and(|b| !b.is_ascii_whitespace()) {
        *pos += 1;
    }
    Ok(&bytes[start..*pos])
}

fn number(bytes: &[u8], pos: &mut usize) -> Result<usize, String> {
    let t = token(bytes, pos)?;
    if t.is_empty() || t.len() > 9 || !t.iter().all(u8::is_ascii_digit) {
        return Err("invalid number in PPM header".into());
    }
    std::str::from_utf8(t)
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "invalid number in PPM header".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ppm_round_trips_at_8_and_16_bits() {
        let mut img = Image::new(3, 2);
        for (i, v) in img.data.iter_mut().enumerate() {
            *v = i as f32 / 17.0;
        }
        let back8 = Image::from_ppm(&img.to_ppm8(), 100).unwrap();
        assert_eq!(back8.to_u8(), img.to_u8());
        let back16 = Image::from_ppm(&img.to_ppm16(), 100).unwrap();
        for (a, b) in back16.data.iter().zip(&img.data) {
            assert!((a - b).abs() < 1.0 / 65535.0);
        }
    }

    #[test]
    fn headers_with_comments_are_read_and_bad_ones_refused() {
        let ok = b"P6\n# made by vips\n1 1\n255\n\x01\x02\x03";
        assert_eq!(Image::from_ppm(ok, 1).unwrap().to_u8(), vec![1, 2, 3]);
        for bad in [
            &b"P5\n1 1\n255\n\x01"[..],
            b"P6\n1 1\n255\n\x01\x02",
            b"P6\n0 1\n255\n",
            b"P6\n99999 99999\n255\n",
            b"P6\n1 1\n70000\n\x00\x00\x00\x00\x00\x00",
            b"P6\n1",
        ] {
            assert!(Image::from_ppm(bad, 1_000_000).is_err());
        }
    }
}
