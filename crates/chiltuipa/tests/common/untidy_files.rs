//! The "untidy" library (#286): what real music folders have and a tidy fixture does not. Generated, no real music.
//! Folder and file names are plain letters, so that it can be written on every system; the odd names are in the tags.

use super::{id3_frame, id3_tag, text_frames, untidy_covers, wav_as, wav_framed};
use std::path::{Path, PathBuf};

/// One artist, as three records spell the name.
const SPELLINGS: [&str; 3] = ["The Quiet Moth", "the quiet moth", "Quiet Moth, The"];

/// Everything: the covers of `untidy_covers` and covers inside the audio file, one record in three editions, tags that
/// are missing, blank or broken, and long and unusual names. See tests/README.md. `root` must not have it already.
pub fn untidy(root: &Path) {
    untidy_covers(root);
    covers_inside(root);
    layers(root);
    missing_tags(root);
    several_artists(root);
    for (n, name) in untidy_names().iter().enumerate() {
        // The same words as the song, the artist and the record.
        let place = folder(root, "Untidy Names", &format!("Name {n:02}"));
        song(&place.join("1 Song.wav"), &[("TIT2", name), ("TPE1", name), ("TPE2", name), ("TALB", name), ("TYER", "2004"), ("TRCK", "1")]);
    }
}

/// Two names longer than any window is wide, with spaces to cut at and without.
pub fn long_names() -> [String; 2] {
    let words = "Every Street Between the Harbour and the Hill, ".repeat(7);
    [format!("{words}Part One"), format!("Long{}", "aeiou".repeat(80))]
}

/// Names in other scripts and directions, with joined emoji, broken letters and control characters, and the long ones.
pub fn untidy_names() -> Vec<String> {
    let mut names: Vec<String> = [
        "\u{591c}\u{306e}\u{5ead}\u{5712}\u{3068}\u{9577}\u{3044}\u{5f71}",
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}",
        "\u{645}\u{648}\u{633}\u{64a}\u{642}\u{649} \u{627}\u{644}\u{644}\u{64a}\u{644}",
        // A family joined from three, a heart with its variation sign, a flag.
        "Family \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} \u{2764}\u{fe0f} \u{1f1f3}\u{1f1f1} Day",
        // UTF-8 read as Latin-1 once, and a letter that was lost.
        "Caf\u{c3}\u{a9} de la Gare",
        "Lost L\u{fffd}tter",
        // A bell, the start of a colour, a new line and a mark that turns the direction of the text.
        "Bell\u{7} rings",
        "Painted \u{1b}[31mred",
        "Two\nLines",
        "Turned \u{202e}round",
    ].map(String::from).to_vec();
    names.extend(long_names());
    names
}

fn folder(root: &Path, artist: &str, album: &str) -> PathBuf {
    let place = root.join(artist).join(album);
    std::fs::create_dir_all(&place).unwrap();
    place
}

/// Two seconds of stereo at 8000 Hz, a rate the capture device plays.
fn song(path: &Path, tags: &[(&str, &str)]) {
    song_with(path, &text_frames(tags));
}

fn song_with(path: &Path, frames: &[u8]) {
    wav_framed(path, 8000, 16, &[0u8, 2].repeat(32_000), frames);
}

/// "Untidy Inside" has a picture in the song and no picture file; in "Untidy Inside Broken" that picture is none.
fn covers_inside(root: &Path) {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(64, 64, image::Rgb([40, 160, 90])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    for (album, picture) in [("Untidy Inside", png.into_inner()), ("Untidy Inside Broken", b"this is not a png".to_vec())] {
        let mut frames = text_frames(&[("TIT2", "Song"), ("TPE1", "Untidy Artist"), ("TPE2", "Untidy Artist"), ("TALB", album), ("TYER", "2001"), ("TRCK", "1")]);
        // Latin-1, the kind of the picture, "front cover", no description.
        let mut body = b"\0image/png\0\x03\0".to_vec();
        body.extend(picture);
        frames.extend(id3_frame("APIC", &body));
        song_with(&folder(root, "Untidy Artist", album).join("1 Song.wav"), &frames);
    }
}

/// "Layers" as a CD, in 24 bit and in DSD. Only the CD has a cover, and it is hidden behind the better ones.
fn layers(root: &Path) {
    for edition in ["Layers [CD]", "Layers [24-96]", "Layers [DSD]"] {
        let place = folder(root, "Untidy Editions", edition);
        for (n, title) in ["Ground", "Middle", "Top"].iter().enumerate() {
            let number = (n + 1).to_string();
            let tags = [("TIT2", *title), ("TPE1", "Untidy Editions"), ("TPE2", "Untidy Editions"), ("TALB", "Layers"), ("TYER", "2002"), ("TRCK", number.as_str())];
            match edition {
                "Layers [CD]" => wav_as(&place.join(format!("{number} {title}.wav")), 1, 44_100, 16, &tags),
                "Layers [24-96]" => wav_as(&place.join(format!("{number} {title}.wav")), 1, 96_000, 24, &tags),
                _ => dsf(&place.join(format!("{number} {title}.dsf")), &tags),
            }
        }
        if edition == "Layers [CD]" {
            image::RgbImage::from_pixel(64, 64, image::Rgb([90, 90, 200])).save(place.join("cover.png")).unwrap();
        }
    }
}

/// A second of silence in stereo DSD64, with its tag at the end as DSF has it.
fn dsf(path: &Path, tags: &[(&str, &str)]) {
    const RATE: u32 = 2_822_400;
    const BLOCK: usize = 4096;
    let sound = (RATE as usize / 8).div_ceil(BLOCK) * BLOCK * 2;
    let tag = id3_tag(&text_frames(tags));
    let tag_at = 28 + 52 + 12 + sound as u64;
    let mut out = b"DSD ".to_vec();
    out.extend(28u64.to_le_bytes());
    out.extend((tag_at + tag.len() as u64).to_le_bytes());
    out.extend(tag_at.to_le_bytes());
    out.extend(b"fmt ");
    out.extend(52u64.to_le_bytes());
    // Version, raw DSD, stereo, channels, rate, one bit.
    for value in [1, 0, 2, 2, RATE, 1] {
        out.extend(value.to_le_bytes());
    }
    out.extend(u64::from(RATE).to_le_bytes());
    out.extend((BLOCK as u32).to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(b"data");
    out.extend((12 + sound as u64).to_le_bytes());
    out.resize(out.len() + sound, 0x69);
    out.extend(tag);
    std::fs::write(path, out).unwrap();
}

/// Songs without a title, an artist, a year, a genre or a number, and titles that are not one.
fn missing_tags(root: &Path) {
    let moth = |album: &'static str| vec![("TPE1", SPELLINGS[0]), ("TPE2", SPELLINGS[0]), ("TALB", album)];
    let place = folder(root, "The Quiet Moth", "Untidy Titles");
    for (file, title) in [
        ("01 Late Train", None),
        ("Nameless", Some("")),
        ("Spaces", Some("   ")),
        ("04 Seventh", Some("Track 07")),
        ("05 File Name", Some("05_some_song-name_(320kbps).mp3")),
    ] {
        let mut tags = moth("Untidy Titles");
        tags.extend(title.map(|title| ("TIT2", title)));
        song(&place.join(format!("{file}.wav")), &tags);
    }
    // A title with half a letter at its end: nothing can be read of it.
    let mut frames = text_frames(&moth("Untidy Titles"));
    frames.extend(id3_frame("TIT2", &[1, 0xff, 0xfe, b'A', 0, b'B']));
    song_with(&place.join("Odd Bytes.wav"), &frames);

    // No number, and nothing in the file name that could be one.
    let place = folder(root, "The Quiet Moth", "Unnumbered");
    for title in ["Beech", "Ash", "Cedar"] {
        let mut tags = moth("Unnumbered");
        tags.push(("TIT2", title));
        song(&place.join(format!("{title}.wav")), &tags);
    }

    // Nobody is named, in the tags or by a folder.
    let place = root.join("Loose");
    std::fs::create_dir_all(&place).unwrap();
    for (n, title) in ["Wander", "Drift"].iter().enumerate() {
        song(&place.join(format!("{} {title}.wav", n + 1)), &[("TIT2", title), ("TALB", "Loose Songs"), ("TRCK", &(n + 1).to_string())]);
    }
}

/// "Various Artists", in the tag and only by the songs, and one artist in three spellings.
fn several_artists(root: &Path) {
    for (album, credit) in [("Mixed Bag", Some("Various Artists")), ("Uncredited Mix", None)] {
        let place = folder(root, "Mixes", album);
        for (n, artist) in ["Harbour Lights", "Copper Kettle", "Paper Boats"].iter().enumerate() {
            let (number, title) = ((n + 1).to_string(), format!("{artist} Song"));
            let mut tags = vec![("TIT2", title.as_str()), ("TPE1", *artist), ("TALB", album), ("TYER", "1999"), ("TRCK", number.as_str())];
            tags.extend(credit.map(|credit| ("TPE2", credit)));
            song(&place.join(format!("{number} Song.wav")), &tags);
        }
    }
    for (n, name) in SPELLINGS.iter().enumerate() {
        let (album, title) = (format!("Spelling {}", n + 1), format!("Wing {}", n + 1));
        let place = folder(root, "Spellings", &album);
        song(&place.join("1 Wing.wav"), &[("TIT2", &title), ("TPE1", name), ("TPE2", name), ("TALB", &album), ("TYER", "2003"), ("TRCK", "1")]);
    }
}
