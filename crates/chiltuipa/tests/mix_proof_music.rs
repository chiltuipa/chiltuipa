//! Makes the made-up music for the proof in the running program (see docs/test-plan.md); a no-op without
//! `CHILTUIPA_PROOF_MUSIC`.

mod common;

#[test]
fn makes_the_music_for_the_proof() {
    if let Some(dir) = common::write_proof_music() {
        assert!(dir.exists());
    }
}
