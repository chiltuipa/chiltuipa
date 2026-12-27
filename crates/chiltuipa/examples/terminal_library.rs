//! Writes the library the terminal check uses: `terminal_library FOLDER`. Eight albums, each with a cover of one
//! plain colour (the same list is in `tools/terminals`, which looks for these colours in a picture of the screen),
//! one more with no cover at all, and one song each. No real music, no real cover.

#[path = "../tests/common/mod.rs"]
mod common;

/// The colours of the covers, in album order. Keep in step with `COVERS` in tools/terminals/src/main.rs.
const COVERS: [[u8; 3]; 8] = [[18, 170, 88], [200, 64, 196], [238, 152, 12], [28, 118, 228], [124, 200, 22], [232, 38, 118], [120, 70, 190], [150, 90, 40]];

fn main() {
    let root = std::path::PathBuf::from(std::env::args_os().nth(1).expect("terminal_library FOLDER"));
    for n in 1..=9usize {
        let artist = format!("Plain Artist {n}");
        let album = format!("Colour Album {n}");
        let folder = root.join(&artist).join(&album);
        std::fs::create_dir_all(&folder).unwrap();
        if let Some(rgb) = COVERS.get(n - 1) {
            image::RgbImage::from_pixel(600, 600, image::Rgb(*rgb)).save(folder.join("cover.png")).unwrap();
        }
        common::tiny_wav(&folder.join("1 Tone.wav"), &[("TIT2", "Tone"), ("TPE1", &artist), ("TPE2", &artist), ("TALB", &album), ("TRCK", "1"), ("TYER", "2001")]);
    }
}
