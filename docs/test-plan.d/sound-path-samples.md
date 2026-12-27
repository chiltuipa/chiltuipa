order: 270
risk: The sound path changes the samples
test: `tests/sound_path.rs`: FLAC 16/44.1, 24/96, 24/192 and a gapless pair, written by the test, played to the file output and compared byte for byte with the samples; DSD (DSF) is a conversion to PCM, so it is checked for its announced path, exact length, determinism and silence of an idle stream, not for identity. Also the packaging proof for the first seconds of a track on each package
where: CI, `sound.yml` (x86-64 on pull requests; ARM64 too on pushes and manual runs; not a required check); packages by `packaging/proof/prove.sh`
state: partial: not covered are WAV, MP3, Opus, other FLAC encodings, more than two channels, native DSD and DoP, and any real sound device
