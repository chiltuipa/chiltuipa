//! The hit map and the click state under any input.

use chilpa_mouse::{Act, Area, Button, Direction, Kind, List, Map, Mouse, Pointer, Target, Wheel};
use proptest::prelude::*;

fn area() -> impl Strategy<Value = Area> {
    (any::<u16>(), any::<u16>(), any::<u16>(), any::<u16>())
        .prop_map(|(x, y, w, h)| Area::new(x, y, w, h))
}

fn map() -> impl Strategy<Value = Map> {
    (
        prop::collection::vec((area(), 0usize..10), 0..6),
        prop::option::of((area(), any::<usize>(), any::<usize>())),
        prop::option::of(area()),
    )
        .prop_map(|(tabs, list, progress)| Map {
            tabs,
            list: list.map(|(area, first, count)| List { area, first, count }),
            progress,
        })
}

fn kind() -> impl Strategy<Value = Kind> {
    let button = prop_oneof![
        Just(Button::Left),
        Just(Button::Middle),
        Just(Button::Right)
    ];
    let direction = prop_oneof![
        Just(Direction::Up),
        Just(Direction::Down),
        Just(Direction::Left),
        Just(Direction::Right)
    ];
    prop_oneof![
        button.clone().prop_map(Kind::Down),
        button.clone().prop_map(Kind::Up),
        button.prop_map(Kind::Drag),
        Just(Kind::Moved),
        direction.prop_map(Kind::Wheel)
    ]
}

fn pointer() -> impl Strategy<Value = Pointer> {
    (any::<u16>(), any::<u16>(), kind(), any::<bool>()).prop_map(|(x, y, kind, modified)| Pointer {
        x,
        y,
        kind,
        modified,
    })
}

proptest! {
    #[test]
    fn a_hit_is_inside_what_was_drawn_and_a_row_exists(map in map(), x in any::<u16>(), y in any::<u16>()) {
        match map.hit(x, y) {
            Some(Target::Row(row)) => {
                let list = map.list.unwrap();
                prop_assert!(list.area.contains(x, y));
                prop_assert!(row < list.count && row >= list.first);
            }
            Some(Target::Progress(at)) => {
                prop_assert!(at <= 1000);
                prop_assert!(map.progress.unwrap().contains(x, y));
            }
            Some(Target::Tab(_)) => prop_assert!(map.tabs.iter().any(|(area, _)| area.contains(x, y))),
            None => {}
        }
    }

    #[test]
    fn nothing_is_hit_in_an_empty_map(x in any::<u16>(), y in any::<u16>()) {
        prop_assert_eq!(Map::default().hit(x, y), None);
    }

    #[test]
    fn any_stream_of_reports_gives_rows_that_exist_and_never_panics(map in map(), reports in prop::collection::vec((pointer(), 0u64..2000), 0..60)) {
        let mut mouse = Mouse::default();
        let mut now = 0u64;
        for (pointer, step) in reports {
            now += step;
            match mouse.handle(&map, pointer, now) {
                Some(Act::Select(row) | Act::Open(row)) => prop_assert!(map.list.is_some_and(|list| row < list.count)),
                Some(Act::Seek(at)) => prop_assert!(at <= 1000),
                Some(Act::Tab(_)) | None => {}
            }
            let moved = mouse.scroll(30);
            prop_assert!(moved.abs() <= 30);
        }
    }

    #[test]
    fn an_open_is_always_the_second_press_on_one_row_within_the_window(first in 0u16..10, second in 0u16..10, gap in 0u64..1000) {
        let map = Map { list: Some(List { area: Area::new(0, 0, 10, 10), first: 0, count: 10 }), ..Map::default() };
        let mut mouse = Mouse::default();
        let press = |y| Pointer { x: 0, y, kind: Kind::Down(Button::Left), modified: false };
        mouse.handle(&map, press(first), 100);
        let act = mouse.handle(&map, press(second), 100 + gap);
        let double = first == second && gap <= mouse.double_ms;
        prop_assert_eq!(matches!(act, Some(Act::Open(_))), double);
    }

    #[test]
    fn the_wheel_never_moves_more_than_the_limit_and_keeps_its_sign(notches in prop::collection::vec(-5i32..5, 0..200), limit in 0usize..100) {
        let mut wheel = Wheel::default();
        let sum: i32 = notches.iter().sum();
        for n in &notches { wheel.add(*n); }
        let moved = wheel.take(limit);
        prop_assert!(moved.unsigned_abs() as usize <= limit);
        prop_assert!(moved == 0 || moved.signum() == sum.signum());
        prop_assert_eq!(wheel.take(limit), 0);
    }
}
