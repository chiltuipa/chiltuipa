//! Keys typed while the terminal was asked something reach the window, in
//! order, a paste as one paste.

mod common;

use chiltuipa::typed::{events_from_bytes, keep, replay};
use common::{app, turn};

#[test]
fn kept_keys_and_pastes_are_given_to_the_window_in_order_once() {
    let _turn = turn();
    let mut app = app(false, false);
    keep(events_from_bytes(b":se\x1b[200~ek x\ry\x1b[201~z"));
    assert!(replay(&mut app));
    let line = app.command.as_ref().expect("the colon opened the command line");
    assert_eq!(line.text, "seek xyz", "the paste lost its Return and did not submit");
    assert!(!replay(&mut app), "given once");
}
