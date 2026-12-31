//! The blind test with a player that makes no sound and writes down what it was given.
mod common;

use chilpa_chiltuipa_dj_judge::blind::{self, Answer, Better, Counts, Listener, Opinion, Player, Test};
use chilpa_chiltuipa_dj_judge::{wav, Take};
use std::io;
use std::path::{Path, PathBuf};

/// A folder that is gone after the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let folder = std::env::temp_dir().join(format!("dj-judge-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("work")).unwrap();
        Folder(folder)
    }

    fn clip(&self, name: &str, hz: f64, level: f64) {
        let tone = (0..11_025).map(|i| (level * (std::f64::consts::TAU * hz * f64::from(i) / 11_025.0).sin()) as f32).collect();
        std::fs::write(self.0.join(name), wav::write(&Take::new(11_025, 1, tone).unwrap())).unwrap();
    }

    /// Ours is a tone of 300 Hz, the plain one of 600 Hz, and four times as quiet.
    fn pairs(&self, count: usize) -> Vec<blind::Pair> {
        for n in 0..count {
            self.clip(&format!("pair {n}.ours.wav"), 300.0, 0.4);
            self.clip(&format!("pair {n}.plain.wav"), 600.0, 0.1);
        }
        blind::pairs(&self.0).unwrap().0
    }

    fn run(&self, pairs: &[blind::Pair], answers: &str, player: &mut Silent) -> (io::Result<Listener>, String) {
        let mut out = Vec::new();
        let test = Test { pairs, result: &self.0.join("blind.txt"), work: &self.0.join("work"), seed: 7 };
        let listener = blind::run(&test, answers.as_bytes(), &mut out, player);
        (listener, String::from_utf8(out).unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// Keeps for each clip whether it is ours, and how loud it is.
#[derive(Default)]
struct Silent {
    played: Vec<(bool, f64)>,
    stopped: usize,
}

impl Player for Silent {
    fn play(&mut self, file: &Path) -> io::Result<()> {
        let clip = wav::read(&std::fs::read(file)?).unwrap();
        let crossings = clip.samples().windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        let power = clip.samples().iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / clip.samples().len() as f64;
        self.played.push((crossings < 900, 10.0 * power.log10()));
        Ok(())
    }

    fn stop(&mut self) { self.stopped += 1; }
}

#[test]
fn the_answers_go_to_the_right_clip() {
    let folder = Folder::new("answers");
    let pairs = folder.pairs(6);
    assert_eq!(pairs.len(), 6);
    let mut player = Silent::default();
    // No DJ. The first clip is always good, the second one is bad and hurts, and the first is better.
    let (listener, page) = folder.run(&pairs, &format!("n\n{}", "g\nn\nb\ny\nf\n".repeat(6)), &mut player);
    let listener = listener.unwrap();
    assert_eq!(listener.answers.len(), 6);
    assert_eq!(player.played.len(), 12);
    let mut ours_first = 0;
    for ((i, first), clips) in listener.order(&pairs).into_iter().zip(player.played.chunks(2)) {
        let answer = listener.answers[&pairs[i].name];
        // What was played first is what the order says, and what was said about it is kept for it.
        assert_eq!(clips[0].0, first);
        assert_ne!(clips[0].0, clips[1].0);
        assert_eq!(answer.ours, Opinion { good: first, hurt: !first });
        assert_eq!(answer.plain, Opinion { good: !first, hurt: first });
        assert_eq!(answer.better, if first { Better::Ours } else { Better::Plain });
        // Both at the same loudness, though one file is 12 dB quieter.
        assert!((clips[0].1 - clips[1].1).abs() < 0.5, "{clips:?}");
        ours_first += usize::from(first);
    }
    assert_eq!(ours_first, 3);
    // Nothing on the page tells which is which.
    assert!(!page.contains("ours") && !page.contains("plain") && !page.contains("pair 0"), "{page}");
    // Plain lines for a screen reader: nothing moves the cursor.
    assert!(page.chars().all(|c| c == '\n' || !c.is_control()));
    assert!(std::fs::read_dir(folder.0.join("work")).unwrap().next().is_none());
}

#[test]
fn a_listener_stops_and_goes_on_later() {
    let folder = Folder::new("later");
    let pairs = folder.pairs(3);
    let mut player = Silent::default();
    // A DJ, one pair, a wrong key and a clip again in the second, then no more.
    let (first, page) = folder.run(&pairs, "y\ng\nn\ng\nn\ne\nx\n1\ng\nq\n", &mut player);
    let first = first.unwrap();
    assert!(first.dj && first.answers.len() == 1);
    assert!(page.contains("not one of the answers") && page.contains("1 of 3 pairs are done"), "{page}");
    assert_eq!(player.played.len(), 4);
    assert_eq!(player.played[2], player.played[3]);
    assert!(player.stopped >= 1);
    // The second pair is asked again from its beginning; the first is not.
    let (all, page) = folder.run(&pairs, &"b\nn\nb\nn\ns\n".repeat(2), &mut player);
    let all = all.unwrap();
    assert!(page.starts_with("Pair 2 of 3."), "{page}");
    assert_eq!((all.answers.len(), all.seed, all.dj), (3, 7, true));
    assert!(first.answers.iter().all(|(name, answer)| all.answers[name] == *answer));
}

#[test]
fn a_file_that_is_no_result_is_not_written_over() {
    let folder = Folder::new("other");
    let pairs = folder.pairs(1);
    std::fs::write(folder.0.join("blind.txt"), "a shopping list\n").unwrap();
    let (end, _) = folder.run(&pairs, "n\ng\nn\ng\nn\ne\n", &mut Silent::default());
    assert_eq!(end.unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert_eq!(std::fs::read_to_string(folder.0.join("blind.txt")).unwrap(), "a shopping list\n");
}

#[test]
fn what_lies_beside_the_result_is_not_touched() {
    let folder = Folder::new("beside");
    let pairs = folder.pairs(1);
    let beside = folder.0.join("blind.txt.new");
    let result = || Listener::read(&std::fs::read_to_string(folder.0.join("blind.txt")).unwrap()).unwrap();
    let count = || std::fs::read_dir(&folder.0).unwrap().count();
    std::fs::write(&beside, "somebody's\n").unwrap();
    let before = count();
    folder.run(&pairs, "n\ng\nn\ng\nn\ne\n", &mut Silent::default()).0.unwrap();
    assert_eq!(result().answers.len(), 1);
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "somebody's\n");
    // The result is new, and nothing else is left behind.
    assert_eq!(count(), before + 1);

    #[cfg(unix)]
    {
        let other = Folder::new("outside");
        let outside = other.0.join("letter.txt");
        std::fs::write(&outside, "a letter\n").unwrap();
        std::fs::remove_file(&beside).unwrap();
        std::fs::remove_file(folder.0.join("blind.txt")).unwrap();
        std::os::unix::fs::symlink(&outside, &beside).unwrap();
        folder.run(&pairs, "n\ng\nn\ng\nn\ne\n", &mut Silent::default()).0.unwrap();
        assert_eq!(result().answers.len(), 1);
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "a letter\n");
        assert_eq!(std::fs::read_link(&beside).unwrap(), outside);
        assert!(!std::fs::symlink_metadata(folder.0.join("blind.txt")).unwrap().file_type().is_symlink());
    }
}

#[test]
fn a_clip_without_its_partner_is_named() {
    let folder = Folder::new("alone");
    folder.pairs(1);
    folder.clip("half.ours.wav", 300.0, 0.4);
    let (pairs, alone) = blind::pairs(&folder.0).unwrap();
    assert_eq!((pairs.len(), alone), (1, vec!["half".to_string()]));
}

fn listener(dj: bool, count: usize, good: usize, hurt: usize, worse: usize) -> Listener {
    let answer = |n: usize| Answer {
        ours: Opinion { good: n < good, hurt: n < hurt },
        plain: Opinion { good: true, hurt: false },
        better: if n < worse { Better::Plain } else { Better::Same },
    };
    Listener { dj, seed: 1, answers: (0..count).map(|n| (format!("pair {n}"), answer(n))).collect() }
}

#[test]
fn sixteen_good_none_that_hurts_and_fifteen_no_worse_pass() {
    let passed = |l: Listener| Counts::of([&l]).passed();
    assert_eq!(passed(listener(false, 20, 16, 0, 5)), Some(true));
    assert_eq!(passed(listener(false, 20, 15, 0, 5)), Some(false));
    assert_eq!(passed(listener(false, 20, 20, 1, 0)), Some(false));
    assert_eq!(passed(listener(false, 20, 20, 0, 6)), Some(false));
    assert_eq!(passed(listener(false, 19, 19, 0, 0)), None);
    assert_eq!(passed(listener(false, 40, 32, 0, 10)), Some(true));
}

#[test]
fn the_report_counts_djs_apart_and_a_result_comes_back_as_it_was() {
    let (dj, other) = (listener(true, 20, 12, 1, 9), listener(false, 20, 18, 0, 2));
    for l in [&dj, &other] { assert_eq!(Listener::read(&l.text()).as_ref(), Some(l)); }
    let report = blind::report(&[("a.txt".into(), dj), ("b.txt".into(), other)]);
    assert!(report.contains("1 with DJ experience: 20 pairs; ours good 12, hurt 1, no worse than the crossfade 11;"), "{report}");
    assert!(report.contains("1 without DJ experience: 20 pairs; ours good 18, hurt 0, no worse than the crossfade 18;"), "{report}");
    assert!(Listener::read("").is_none() && Listener::read("pair\ta\tours\tgood\n").is_none());
}
