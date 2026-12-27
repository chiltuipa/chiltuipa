//! The covers of a page of shelves are all made, not only the last few asked for.

mod common;

use chiltuipa::art::{Gallery, Kind};
use chiltuipa::cells::{Depth, Shapes};
use common::turn;
use std::time::{Duration, Instant};

#[test]
fn a_page_of_thirty_tiles_has_all_its_covers_made() {
    let _turn = turn();
    let folder = std::env::temp_dir().join(format!("chiltuipa-gallery-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let paths: Vec<String> = (0..30u8).map(|n| {
        let path = folder.join(format!("cover{n}.png"));
        image::RgbImage::from_fn(120, 120, |x, y| image::Rgb([n.wrapping_mul(8), (x % 256) as u8, (y % 256) as u8])).save(&path).unwrap();
        path.to_string_lossy().into_owned()
    }).collect();
    let mut gallery = Gallery::new(Kind::Cells { shapes: Shapes::Octants, depth: Depth::True, cell: (10, 20) });
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        // Drawn as a page is: every tile asks each frame, what is not ready yet is asked again.
        let made = paths.iter().filter(|path| gallery.get(path, 16, 8).is_some()).count();
        if made == paths.len() {
            break;
        }
        gallery.collect();
        assert!(Instant::now() < until, "only {made} of 30 covers were made");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(gallery.ready(), 30);
    let _ = std::fs::remove_dir_all(&folder);
}
