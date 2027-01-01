// SPDX-License-Identifier: MPL-2.0
// Origin: mixless (https://github.com/backrunner/mixless, commit 5896796a49b47b9653c969c724ac32d120c64621), crates/mixless-analyze/src/structure/melodic_tests.rs
// Changes: Kept only the standalone test silent_pre_drop_breath_stays_in_the_build; omitted measured_melodic_pauses_do_not_become_exit_cues because it depends on Analyzer and automatic_cues which are not taken.

use super::*;

#[test]
fn silent_pre_drop_breath_stays_in_the_build() {
    let mut bars = super::tests::bars(48);
    for (i, b) in bars[16..24].iter_mut().enumerate() {
        b.rms = 0.08;
        b.low_db = -34.;
        b.kick_salience = 0.2;
        b.onset_density = 2. + i as f32 * 2.;
        b.high_db = -28. + i as f32;
    }
    bars[23].rms = 0.;
    bars[23].onset_density = 0.;
    bars[23].low_db = -120.;
    bars[23].high_db = -120.;
    let (sections, _) = detect(
        &mut bars,
        &(0..=48).map(|i| i as f32 * 2.).collect::<Vec<_>>(),
    );
    assert!(
        sections
            .iter()
            .any(|s| s.label == S::BuildUp && s.start_sec <= 40. && s.end_sec == 48.),
        "{sections:?}"
    );
    assert!(!sections.iter().any(|s| s.label == S::Silence));
}
