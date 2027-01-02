//! The network calculated here gives the numbers of the original program. The real weights are not in the repository,
//! so both get the same made-up ones: `ANSWERS` is what the small network of Beat This! said in PyTorch to `wave()`
//! with the weights of `file()`, for a beat and for the first beat of a bar.
mod common;

use chilpa_chiltuipa_beats::{Error, Model, CERTAIN_LEAST, CERTAIN_MOST_STRETCH, CERTAIN_MOST_WITH_MODEL};
use common::{Song, RATE};
use std::io::Write;
use std::time::Instant;

const ANSWERS: [(f64, f64); 20] = [
    (0.48376, 1.59498), (-0.51695, 0.84459), (-1.35133, 0.39103), (-1.41910, 0.49084), (-1.29123, 0.73182),
    (-1.27559, 0.77060), (-1.10066, 0.85585), (-1.23530, 0.82820), (-1.23373, 0.83988), (-1.00458, 0.90259),
    (-1.06083, 0.78896), (-1.10341, 0.72605), (-1.11386, 0.81601), (-1.06265, 0.78439), (-1.04520, 0.82284),
    (-1.24286, 0.86207), (-1.07588, 0.93328), (-1.10739, 0.90484), (-0.91725, 0.63702), (-0.66407, 0.78557),
];

/// Numbers from -1 to 1 that every program can make again.
struct Numbers(u32);

impl Numbers {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (f64::from(self.0 as i32) / 2_147_483_648.0) as f32
    }
}

fn wave(samples: usize) -> Vec<f64> {
    let mut numbers = Numbers(7);
    (0..samples).map(|n| f64::from(0.2 * numbers.next() + 0.3 * (n as f32 * 0.09).sin())).collect()
}

/// Every list of the file in its order: how many numbers, and what they lie around and how far.
fn lists() -> Vec<(usize, f32, f32)> {
    type Lists = Vec<(usize, f32, f32)>;
    let weights = |inputs: usize, out: usize| (inputs * out, 0.0, 1.7 / (inputs as f32).sqrt());
    let normal = |lists: &mut Lists, size: usize| lists.extend([(size, 1.0, 0.2), (size, 0.0, 0.1), (size, 0.0, 0.1), (size, 1.0, 0.5), (0, 0.0, 0.0)]);
    let layer = |lists: &mut Lists, size: usize| {
        lists.extend([(size, 1.0, 0.2), weights(size, size * 3), weights(size, size / 32), (size / 32, 0.0, 0.1), weights(size, size)]);
        lists.extend([(size, 1.0, 0.2), weights(size, size * 4), (size * 4, 0.0, 0.1), weights(size * 4, size), (size, 0.0, 0.1)]);
    };
    let mut lists = Vec::new();
    normal(&mut lists, 128);
    lists.push(weights(12, 32));
    normal(&mut lists, 32);
    // The speeds at which the pairs of a head turn; the file has them once.
    lists.push((16, 0.5, 0.4));
    for size in [32, 64, 128] {
        layer(&mut lists, size);
        layer(&mut lists, size);
        lists.push(weights(size * 6, size * 2));
        normal(&mut lists, size * 2);
    }
    lists.extend([weights(1024, 128), (128, 0.0, 0.1)]);
    for _ in 0..6 { layer(&mut lists, 128); }
    lists.extend([(128, 1.0, 0.2), weights(128, 2), (2, 0.0, 0.1)]);
    lists
}

/// A file laid out like the real one: a ZIP archive with an entry for each list, nothing compressed.
fn file() -> Vec<u8> {
    let (mut file, mut table, mut numbers) = (Vec::new(), Vec::new(), Numbers(1));
    let lists = lists();
    for (n, (count, around, far)) in lists.iter().enumerate() {
        // The empty ones hold one whole number of 8 bytes that nobody needs.
        let body: Vec<u8> = if *count == 0 { vec![0; 8] } else { (0..*count).flat_map(|_| (around + far * numbers.next()).to_le_bytes()).collect() };
        let name = format!("made/data/{n}");
        let (size, begin) = ((body.len() as u32).to_le_bytes(), (file.len() as u32).to_le_bytes());
        file.extend(b"PK\x03\x04");
        file.extend([0; 14]);
        file.extend([size, size].concat());
        // Real files fill up to the next 64 bytes here.
        file.extend([name.len() as u8, 0, 5, 0]);
        file.extend(name.as_bytes());
        file.extend([0; 5]);
        file.extend(body);
        table.extend(b"PK\x01\x02");
        table.extend([0; 16]);
        table.extend([size, size].concat());
        table.extend([name.len() as u8, 0]);
        table.extend([0; 12]);
        table.extend(begin);
        table.extend(name.as_bytes());
    }
    let (begin, size, count) = ((file.len() as u32).to_le_bytes(), (table.len() as u32).to_le_bytes(), (lists.len() as u16).to_le_bytes());
    file.extend(table);
    file.extend(b"PK\x05\x06\0\0\0\0");
    file.extend([count, count].concat());
    file.extend([size, begin].concat());
    file.extend([0, 0]);
    file
}

#[test]
fn it_says_what_the_original_says() {
    let answers = Model::unchecked(&file()).unwrap().raw(&wave(441 * 19));
    assert_eq!(answers.len(), ANSWERS.len());
    for (n, (a, b)) in answers.iter().zip(ANSWERS).enumerate() {
        assert!((a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3, "answer {n}: {a:?}, the original says {b:?}");
    }
}

#[test]
fn only_the_known_file_is_read() {
    let file = file();
    assert_eq!(Model::read(&file).err(), Some(Error::OtherModel));
    assert_eq!(Model::read(&[]).err(), Some(Error::OtherModel));
    // Behind the checksum nothing panics either.
    for cut in [0, 3, 21, 22, 500, file.len() / 2, file.len() - 1] { assert_eq!(Model::unchecked(&file[..cut]).err(), Some(Error::BrokenModel), "{cut}"); }
}

/// The weights are made up, so the beats are nonsense; the form of the answer holds all the same.
#[test]
fn whatever_the_network_says_the_answer_is_well_formed() {
    let model = Model::unchecked(&file()).unwrap();
    let (song, _) = Song { seconds: 12.0, ..Song::default() }.play();
    let pieces = [Vec::new(), vec![0.5], vec![0.1; 600], vec![0.0; RATE as usize * 6], vec![f32::MAX; RATE as usize * 2], song];
    for samples in pieces {
        let found = model.look(&samples, RATE, 3.0).unwrap();
        let end = 3.0 + samples.len() as f64 / f64::from(RATE) + 1e-9;
        assert!(found.beats.windows(2).all(|w| w[0].time < w[1].time));
        for beat in &found.beats {
            assert!((3.0..=end).contains(&beat.time) && (CERTAIN_LEAST..=CERTAIN_MOST_WITH_MODEL).contains(&beat.certainty), "{beat:?}");
            assert!(beat.place <= 4 && (beat.place == 0) == (beat.place_certainty == 0.0) && beat.place_certainty <= beat.certainty, "{beat:?}");
            assert!((0.0..=CERTAIN_MOST_STRETCH).contains(&beat.stretch_certainty), "{beat:?}");
        }
        assert_eq!(found, model.look(&samples, RATE, 3.0).unwrap());
    }
    assert_eq!(model.look(&[0.0], 7_999, 0.0), Err(Error::Rate(7_999)));
}

#[test]
fn thread_count_gives_bit_for_bit_identical_answer() {
    let model = Model::unchecked(&file()).unwrap();
    // 10.0 s gives 501 moments (513 with edges, i.e. 4 * 128 + 1), leaving a 1-row attention block.
    // 32.0 s gives 1601 moments, crossing the 30 s piece boundary in Model::listen.
    for seconds in [10.0, 12.0, 32.0] {
        let (song, _) = Song { seconds, ..Song::default() }.play();
        let one = model.look_with_threads(&song, RATE, 0.0, 1).unwrap();
        let one_alone = chilpa_chiltuipa_beats::look_with_threads(&song, RATE, 0.0, 1).unwrap();
        assert_eq!(one_alone, chilpa_chiltuipa_beats::look(&song, RATE, 0.0).unwrap(), "seconds={seconds}");
        assert_eq!(one, model.look(&song, RATE, 0.0).unwrap(), "seconds={seconds}");
        for threads in [2, 3, 4] {
            assert_eq!(model.look_with_threads(&song, RATE, 0.0, threads).unwrap(), one, "seconds={seconds} model threads={threads}");
            assert_eq!(chilpa_chiltuipa_beats::look_with_threads(&song, RATE, 0.0, threads).unwrap(), one_alone, "seconds={seconds} alone threads={threads}");
        }
    }
    // Compare raw network outputs directly so later rounding cannot hide a 1-ULP difference.
    for (seconds, want_moments) in [(10usize, 501usize), (32, 1601)] {
        let wave_s = wave(22_050 * seconds);
        let raw_one: Vec<(u64, u64)> = model.raw_with_threads(&wave_s, 1).unwrap().into_iter().map(|(b, f)| (b.to_bits(), f.to_bits())).collect();
        assert_eq!(raw_one.len(), want_moments, "seconds={seconds}");
        for threads in [2, 3, 4] {
            let raw_t: Vec<(u64, u64)> = model.raw_with_threads(&wave_s, threads).unwrap().into_iter().map(|(b, f)| (b.to_bits(), f.to_bits())).collect();
            assert_eq!(raw_t, raw_one, "raw {seconds}.0s threads={threads}");
        }
    }
}

/// On GitHub's Macs this runs with every change, and the page of the run shows the time. Elsewhere by hand:
/// `cargo test -p chilpa-chiltuipa-beats --test network faster -- --ignored`. The time does not depend on what the
/// weights are, so the made-up ones do.
#[test]
#[cfg_attr(not(target_arch = "aarch64"), ignore = "the figures for x86-64 come from the example `measure` with the real model")]
fn listening_is_faster_than_the_music() {
    let model = Model::unchecked(&file()).unwrap();
    let (song, _) = Song { seconds: 45.0, rate: 44_100, ..Song::default() }.play();
    // The other tests run beside this one: the quickest of three is nearest to what it takes alone.
    let took = |model: Option<&Model>, threads: usize| (0..3).map(|_| {
        let begin = Instant::now();
        let found = match model {
            Some(model) => model.look_with_threads(&song, 44_100, 0.0, threads),
            None => chilpa_chiltuipa_beats::look_with_threads(&song, 44_100, 0.0, threads),
        };
        found.unwrap();
        begin.elapsed().as_secs_f64()
    }).fold(f64::MAX, f64::min);
    let (one, two, alone) = (took(Some(&model), 1), took(Some(&model), 2), took(None, 1));
    let said = format!(
        "45 s of music in {one:.2} s on one core, {two:.2} s on two, {alone:.2} s without the model ({}, {})",
        std::env::consts::ARCH, std::env::consts::OS,
    );
    // Not `println!`, which a test that passes keeps to itself.
    let note = if std::env::var_os("GITHUB_ACTIONS").is_some() { "::notice title=finding the beats::" } else { "" };
    writeln!(std::io::stdout(), "\n{note}{said}").unwrap();
    assert!(one < 45.0 && alone < 45.0, "{said}");
}
