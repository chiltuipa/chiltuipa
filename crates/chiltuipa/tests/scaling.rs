//! The resizer against ImageMagick's.
//!
//! `detail.png` is the source and `reference.png` what
//! `magick detail.png -colorspace RGB -filter Lanczos -resize 80x80! -colorspace sRGB reference.png`
//! made of it (tools/make-reference.sh).

use chiltuipa::scale;
use image::{imageops, RgbImage};

fn open(name: &str) -> RgbImage {
    image::open(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap().into_rgb8()
}

fn psnr(a: &RgbImage, b: &RgbImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let squared: f64 = a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| f64::from(i32::from(*a) - i32::from(*b)).powi(2)).sum();
    10.0 * (255.0f64.powi(2) / (squared / a.as_raw().len() as f64).max(1e-9)).log10()
}

#[test]
fn it_matches_the_reference_and_the_simple_way_does_not() {
    let (source, reference) = (open("detail.png"), open("reference.png"));
    let ours = psnr(&scale::finished(&scale::resize(&source, 80, 80)), &reference);
    let stored = psnr(&imageops::resize(&source, 80, 80, imageops::FilterType::Lanczos3), &reference);
    println!("linear light {ours:.1} dB, stored values {stored:.1} dB");
    assert!(ours > 45.0, "{ours:.1} dB");
    assert!(stored < ours - 10.0, "the picture has no detail that tells them apart: {stored:.1} dB");
}
