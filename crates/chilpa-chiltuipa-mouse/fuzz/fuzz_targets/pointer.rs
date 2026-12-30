#![no_main]
//! Arbitrary bytes as a map and a stream of pointer reports: no panic, and
//! every row an answer names is a row the map has.

use chilpa_chiltuipa_mouse::{Act, Area, Button, Direction, Kind, List, Map, Mouse, Pointer};
use libfuzzer_sys::fuzz_target;

fn word(bytes: &mut &[u8]) -> u16 {
    let (head, rest) = bytes.split_at(bytes.len().min(2));
    *bytes = rest;
    head.iter().fold(0u16, |all, b| all << 8 | u16::from(*b))
}

fn area(bytes: &mut &[u8]) -> Area {
    Area::new(word(bytes), word(bytes), word(bytes), word(bytes))
}

fuzz_target!(|data: &[u8]| {
    let mut bytes = data;
    let mut map = Map::default();
    for _ in 0..(word(&mut bytes) % 4) {
        map.tabs.push((area(&mut bytes), usize::from(word(&mut bytes) % 8)));
    }
    if word(&mut bytes) % 2 == 0 {
        map.list = Some(List { area: area(&mut bytes), first: usize::from(word(&mut bytes)) << 40 | usize::from(word(&mut bytes)), count: usize::from(word(&mut bytes)) << 40 | usize::from(word(&mut bytes)) });
    }
    if word(&mut bytes) % 2 == 0 {
        map.progress = Some(area(&mut bytes));
    }
    let mut mouse = Mouse::default();
    let mut now = 0u64;
    while !bytes.is_empty() {
        let (kind, button) = (word(&mut bytes), [Button::Left, Button::Middle, Button::Right][usize::from(word(&mut bytes)) % 3]);
        let kind = match kind % 5 {
            0 => Kind::Down(button),
            1 => Kind::Up(button),
            2 => Kind::Drag(button),
            3 => Kind::Moved,
            _ => Kind::Wheel([Direction::Up, Direction::Down, Direction::Left, Direction::Right][usize::from(word(&mut bytes)) % 4]),
        };
        let pointer = Pointer { x: word(&mut bytes), y: word(&mut bytes), kind, modified: word(&mut bytes) % 7 == 0 };
        now = now.saturating_add(u64::from(word(&mut bytes)));
        match mouse.handle(&map, pointer, now) {
            Some(Act::Select(row) | Act::Open(row) | Act::Menu(row)) => assert!(map.list.is_some_and(|list| row < list.count)),
            Some(Act::Seek(at)) => assert!(at <= 1000),
            Some(Act::Tab(_)) | None => {}
        }
        assert!(mouse.scroll(40).abs() <= 40);
    }
});
