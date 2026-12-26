//! Resizing in linear light with Lanczos.
//!
//! Averaging sRGB values as they are stored darkens fine detail: black and
//! white in equal parts come out at 128, which a screen shows at a fifth of
//! white's light, not at half.

use image::{imageops, ImageBuffer, Rgb, RgbImage};
use std::sync::OnceLock;

/// A picture in linear light, one value from 0 to 1 per channel.
pub type Linear = ImageBuffer<Rgb<f32>, Vec<f32>>;

fn table() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|value| {
            let v = value as f32 / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        })
    })
}

pub fn to_linear(value: u8) -> f32 {
    table()[usize::from(value)]
}

/// Linear light as sRGB keeps it, still from 0 to 1.
pub fn encoded(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

pub fn to_srgb(v: f32) -> u8 {
    (encoded(v) * 255.0).round() as u8
}

/// `source` at exactly `width` x `height`, in linear light.
pub fn resize(source: &RgbImage, width: u32, height: u32) -> Linear {
    let mut light = Linear::new(source.width(), source.height());
    for (to, from) in light.pixels_mut().zip(source.pixels()) {
        to.0 = from.0.map(to_linear);
    }
    if (width, height) == source.dimensions() {
        return light;
    }
    imageops::resize(&light, width.max(1), height.max(1), imageops::FilterType::Lanczos3)
}

pub fn finished(light: &Linear) -> RgbImage {
    let mut out = RgbImage::new(light.width(), light.height());
    for (to, from) in out.pixels_mut().zip(light.pixels()) {
        to.0 = from.0.map(to_srgb);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_survives_the_trip() {
        assert!((0..=255u8).all(|v| to_srgb(to_linear(v)) == v));
    }

    #[test]
    fn a_checkerboard_keeps_its_light() {
        let board = RgbImage::from_fn(128, 128, |x, y| Rgb([if (x + y) % 2 == 0 { 255 } else { 0 }; 3]));
        let small = finished(&resize(&board, 16, 16));
        // Half the light is 188 in sRGB; averaging the stored values gives 128.
        let middle = small.get_pixel(8, 8).0[0];
        assert!((187..=189).contains(&middle), "{middle}");
    }
}
