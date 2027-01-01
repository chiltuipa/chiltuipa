//! The network calculated here gives the numbers of the original program. The real weights are not in the repository,
//! so both get the same made-up ones: `ANSWERS` is what PretrainedSED's `frame_mn10` said in PyTorch 2.16 to `wave()`
//! with the weights of `file()`.
#[path = "common/made.rs"]
mod made;

use chilpa_chiltuipa_voices::{Error, Model, Sound};
use made::{file, Numbers};

const ANSWERS: [f32; 16] = [
    1.66872, 1.67254, 1.67772, 1.67851, 1.67897, 1.67902, 1.67904, 1.67904, 1.67905, 1.67904, 1.67903, 1.67906, 1.67851, 1.67860, 1.67355, 1.65360,
];

fn wave(samples: usize) -> Vec<f32> {
    let mut numbers = Numbers(7);
    (0..samples).map(|n| 0.2 * numbers.next() + 0.3 * (n as f32 * 0.09).sin()).collect()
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
