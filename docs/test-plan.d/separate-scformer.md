risk: SC-Former four-part separation corrupts STFT/ISTFT framing, drifts from the reference PyTorch model, ignores cancellation, or exceeds memory limits
test: `crates/chilpa-chiltuipa-separate/src/scformer.rs` unit tests (`frame_counts_match_msst`, `stft_istft_round_trip_identity_mask`, `separate_four_respects_cancel`, `no_border_pad_direct_crossfade_round_trip`, `silent_chunk_skips_runner`); real SC-Former Small four-part checkpoint exported with `scripts/convert-scformer.py` and verified via `examples/separate_wav.rs` against PyTorch reference (`rten` 109.69 dB SNR, `ort` 81.44 dB SNR) and measured on 6 real 30 s mixtures for 8, 4 and 2 s chunks (including optimized `sep_rope` + `Loop(7)` + int8 `MatMul` graphs)
where: `cargo test --locked -p chilpa-chiltuipa-separate`
state: exists
