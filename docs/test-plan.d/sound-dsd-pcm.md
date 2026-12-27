order: 280
risk: DSD played as PCM is calculated badly: more noise, distortion or aliasing, less dynamic range, a level off
test: [audioproof](https://github.com/dsd-toolbox/audioproof) measures DSD64 to PCM through Chilpa's file output (`crates/chiltuipa/examples/sound_device.rs`, no sound card) and `audioproof gate` compares it with the [stored limits](https://github.com/chiltuipa/chiltuipa/blob/main/tools/sound/limits/dsd64.json); a worse figure fails
where: [`audioproof.yml`](https://github.com/chiltuipa/chiltuipa/actions/workflows/audioproof.yml): on a pull request that changes the sound path, the engine's pin, the limits or the job; every night and before a release the full set
state: exists (not a required check yet). Level: 6 dB below full scale, as the engine is built; the test protects that it does not change unnoticed. Measures the calculation, not a DAC or loudspeakers
