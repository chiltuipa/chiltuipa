//! What listening costs on 64-bit ARM. The time does not depend on what the weights are, so the made-up ones do.
use crate::{made, Model, Sound};
use std::io::Write;
use std::time::Instant;

/// On GitHub's Macs this runs with every change, and the page of the run shows the time. Elsewhere by hand:
/// `cargo test -p chilpa-chiltuipa-voices --lib speed -- --ignored --nocapture`.
#[test]
#[cfg_attr(not(target_arch = "aarch64"), ignore = "the figure for x86-64 comes from the example `look` with the real model")]
fn listening_is_faster_than_the_music() {
    let model = Model::unchecked(&made::file()).unwrap();
    let mut numbers = made::Numbers(7);
    let samples: Vec<f32> = (0..45 * 44_100 * 2).map(|_| 0.3 * numbers.next()).collect();
    // The other tests run beside this one: the quickest of three is nearest to what it takes alone.
    let took = (0..3).map(|_| {
        let begin = Instant::now();
        model.listen(Sound { samples: &samples, channels: 2, rate: 44_100 }).unwrap().look();
        begin.elapsed().as_secs_f64()
    });
    let took = took.fold(f64::MAX, f64::min);
    let said = format!("45 s of music in {took:.2} s on one core ({}, {})", std::env::consts::ARCH, std::env::consts::OS);
    // Not `println!`, which a test that passes keeps to itself.
    let note = if std::env::var_os("GITHUB_ACTIONS").is_some() { "::notice title=finding the voices::" } else { "" };
    writeln!(std::io::stdout(), "\n{note}{said}").unwrap();
    assert!(took < 45.0, "{said}");
}
