//! The network calculated here gives the numbers of the original program. The real weights are not in the repository,
//! so both get the same made-up ones: `ANSWERS` is what PretrainedSED's `frame_mn10` said in PyTorch 2.16 to `wave()`
//! with the weights of `file()`.
use chilpa_chiltuipa_voices::{Error, Model, Sound};

const ANSWERS: [f32; 16] = [
    1.66872, 1.67254, 1.67772, 1.67851, 1.67897, 1.67902, 1.67904, 1.67904, 1.67905, 1.67904, 1.67903, 1.67906, 1.67851, 1.67860, 1.67355, 1.65360,
];

/// Numbers from -1 to 1 that every program can make again.
struct Numbers(u32);

impl Numbers {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (f64::from(self.0 as i32) / 2_147_483_648.0) as f32
    }
}

fn wave(samples: usize) -> Vec<f32> {
    let mut numbers = Numbers(7);
    (0..samples).map(|n| 0.2 * numbers.next() + 0.3 * (n as f32 * 0.09).sin()).collect()
}

/// Every list of the file in its order: how many numbers, and what they lie around and how far.
fn lists() -> Vec<(usize, f32, f32)> {
    let mut lists = Vec::new();
    let conv = |lists: &mut Vec<_>, each: usize, out: usize| {
        lists.push((each * out, 0.0, 1.7 / (each as f32).sqrt()));
        lists.extend([(out, 1.0, 0.2), (out, 0.0, 0.1), (out, 0.0, 0.1), (out, 1.0, 0.5), (0, 0.0, 0.0)]);
    };
    conv(&mut lists, 9, 16);
    let blocks = [
        (16, 16, 3, 0), (64, 24, 3, 0), (72, 24, 3, 0), (72, 40, 5, 24), (120, 40, 5, 32), (120, 40, 5, 32), (240, 80, 3, 0), (200, 80, 3, 0),
        (184, 80, 3, 0), (184, 80, 3, 0), (480, 112, 3, 120), (672, 112, 3, 168), (672, 160, 5, 168), (960, 160, 5, 240), (960, 160, 5, 240),
    ];
    let mut channels = 16;
    for (inside, out, size, few) in blocks {
        if inside != channels { conv(&mut lists, channels, inside); }
        conv(&mut lists, size * size, inside);
        if few > 0 { lists.extend([(inside * few, 0.0, 0.1), (few, 0.0, 0.1), (few * inside, 0.0, 0.1), (inside, 0.0, 0.1)]); }
        conv(&mut lists, inside, out);
        channels = out;
    }
    conv(&mut lists, 160, 960);
    lists.extend([(447 * 960, 0.0, 0.6), (447, -3.0, 0.5), (447 * 960, 0.0, 0.6), (447, 0.0, 0.6)]);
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
    let answers = Model::unchecked(&file()).unwrap().raw(&wave(10_240));
    assert_eq!(answers.len(), ANSWERS.len());
    for (n, (a, b)) in answers.iter().zip(ANSWERS).enumerate() { assert!((a - b).abs() < 2e-3, "answer {n}: {a}, the original says {b}"); }
}

#[test]
fn only_the_known_file_is_read() {
    let file = file();
    assert_eq!(Model::read(&file).err(), Some(Error::OtherModel));
    assert_eq!(Model::read(&[]).err(), Some(Error::OtherModel));
    // Behind the checksum nothing panics either.
    for cut in [0, 3, 21, 22, 500, file.len() / 2, file.len() - 1] { assert_eq!(Model::unchecked(&file[..cut]).err(), Some(Error::BrokenModel), "{cut}"); }
}

#[test]
fn silence_and_nothing_have_a_curve_of_their_length() {
    let model = Model::unchecked(&file()).unwrap();
    let curve = |samples: &[f32]| model.listen(Sound { samples, channels: 2, rate: 44_100 }).unwrap().values().len();
    assert_eq!(curve(&[]), 0);
    assert_eq!(curve(&[0.0; 44_100]), 50);
}
