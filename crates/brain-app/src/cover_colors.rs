//! Covers made from the theme: soft lights in the accent's hue and its
//! neighbors, up to 40° either side, over a wash of the same. Each is painted
//! once to a PNG in the temp folder, so a note takes one as its cover like any
//! picture, and its card shows it with no special case.

use crate::style::{self, Colors};
use std::path::{Path, PathBuf};

/// How many color covers the tray offers.
pub const COUNT: usize = 4;
/// Width over height: the cover's own shape.
pub const ASPECT: f32 = crate::card_text::COVER_ASPECT;
const WIDTH: u32 = 960;
const HEIGHT: u32 = (WIDTH as f32 / ASPECT) as u32;
/// Each cover's place around the accent's hue, in degrees.
const SHIFTS: [f32; COUNT] = [-40.0, -15.0, 15.0, 40.0];

/// The theme's color covers, painting any that are not on disk yet. A file
/// that cannot be written is left out.
pub fn covers(c: &Colors) -> Vec<PathBuf> {
    let dir = std::env::temp_dir().join("brainstorm-covers");
    let hue = style::oklch_hue(c.color_1);
    let tone = Tone::of(c);
    (0..COUNT)
        .filter_map(|ix| {
            let path = dir.join(format!("color-{:.0}-{}-{WIDTH}x{HEIGHT}-{ix}.png", hue.rem_euclid(360.0), u8::from(c.dark)));
            if path.exists() {
                return Some(path);
            }
            let pixels = paint(hue + SHIFTS[ix] * tone.spread, ix as u64 + 1, tone);
            match write_png(&dir, &path, &pixels) {
                Ok(()) => Some(path),
                Err(e) => {
                    eprintln!("brain: painting a color cover: {e:#}");
                    None
                }
            }
        })
        .collect()
}

/// Lightness and chroma of the lights, and how far their hues stray.
#[derive(Clone, Copy)]
struct Tone {
    l: f32,
    chroma: f32,
    spread: f32,
}

impl Tone {
    /// Pale on light pages. On a dark one the hues stay near the accent:
    /// wide swings there land on olive and brick.
    fn of(c: &Colors) -> Tone {
        if c.dark { Tone { l: 0.62, chroma: 0.1, spread: 0.5 } } else { Tone { l: 0.84, chroma: 0.13, spread: 1.0 } }
    }
}

/// A small, fixed sequence of numbers in [0, 1): the same cover every time.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

struct Light {
    x: f32,
    y: f32,
    rx: f32,
    ry: f32,
    rgb: [f32; 3],
}

fn rgb(c: gpui::Hsla) -> [f32; 3] {
    let c = gpui::Rgba::from(c);
    [c.r, c.g, c.b]
}

/// RGB bytes, row by row: a wash from one side to the other, three lights
/// over it, and a little noise so the 8-bit steps do not show as bands.
fn paint(hue: f32, seed: u64, tone: Tone) -> Vec<u8> {
    let mut r = Seeded(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..4 {
        r.next();
    }
    let wash = [
        rgb(style::oklch(tone.l, tone.chroma * 0.7, hue - 20.0 * tone.spread)),
        rgb(style::oklch(tone.l - 0.04, tone.chroma * 0.7, hue + 20.0 * tone.spread)),
    ];
    let lights: Vec<Light> = [-30.0, 0.0, 30.0]
        .into_iter()
        .map(|offset| {
            let l = tone.l + (r.next() - 0.5) * 0.12;
            let chroma = tone.chroma * (0.8 + r.next() * 0.5);
            let size = 0.45 + r.next() * 0.35;
            Light {
                x: r.next(),
                y: r.next(),
                rx: size,
                ry: (size + 0.3) * ASPECT / 2.0,
                rgb: rgb(style::oklch(l, chroma, hue + offset * tone.spread)),
            }
        })
        .collect();
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 3) as usize);
    for py in 0..HEIGHT {
        let y = py as f32 / HEIGHT as f32;
        for px in 0..WIDTH {
            let x = px as f32 / WIDTH as f32;
            let mut color = mix(wash[0], wash[1], x);
            for light in &lights {
                let d = (((x - light.x) / light.rx).powi(2) + ((y - light.y) / light.ry).powi(2)).sqrt();
                let w = (1.0 - d / 0.7).clamp(0.0, 1.0);
                color = mix(color, light.rgb, w * w * (3.0 - 2.0 * w));
            }
            let noise = (r.next() - 0.5) / 255.0;
            pixels.extend(color.map(|v| ((v + noise).clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    pixels
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Written beside its place and moved in, so a half-written file is never read.
fn write_png(dir: &Path, path: &Path, pixels: &[u8]) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let partial = path.with_extension("partial");
    {
        let file = std::io::BufWriter::new(std::fs::File::create(&partial)?);
        let mut encoder = png::Encoder::new(file, WIDTH, HEIGHT);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(pixels)?;
        writer.finish()?;
    }
    std::fs::rename(&partial, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_is_the_same_every_time_and_differs_from_the_next() {
        let tone = Tone { l: 0.84, chroma: 0.13, spread: 1.0 };
        let first = paint(250.0, 1, tone);
        assert_eq!(first.len(), (WIDTH * HEIGHT * 3) as usize);
        assert_eq!(first, paint(250.0, 1, tone));
        assert_ne!(first, paint(250.0, 2, tone));
    }

    #[test]
    fn covers_are_pictures_a_note_can_take() {
        let c = style::colors_for(crate::backdrop::Backdrop::DEFAULT, style::Accent::from_preference(None));
        let paths = covers(&c);
        assert_eq!(paths.len(), COUNT);
        for path in paths {
            let aspect = brain_core::image_aspect(&path).expect("a png with a size");
            assert!((aspect - ASPECT).abs() < 0.01);
        }
    }
}
