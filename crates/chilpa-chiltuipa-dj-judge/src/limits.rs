//! Limits from what people said, not from guesses.
//!
//! The clips of the blind test are judged by the machine too. For each check the figures of the clips that people
//! liked are laid beside those of the clips they did not like, and the limit that parts them best is told. Nothing is
//! changed by it: somebody looks at it and decides.
use crate::blind::{Listener, Opinion};
use crate::{Check, Verdict};
use std::fmt::Write as _;

/// So many opinions of each kind are needed before anything is said.
pub const OPINIONS_LEAST: usize = 5;
/// How much more often a disliked clip has to be over a limit than a liked one. Less can be chance.
const APART_LEAST: f64 = 0.4;

/// Both clips of a pair as the machine judged them.
#[derive(Debug, Clone, PartialEq)]
pub struct Judged {
    pub name: String,
    pub ours: Verdict,
    pub plain: Verdict,
}

/// How a limit parts the opinions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parted {
    pub limit: f64,
    /// Opinions about clips over the limit: of people who disliked the clip, and of people who liked it.
    pub disliked: usize,
    pub liked: usize,
}

/// The figure of each opinion on a check, and whether the clip was disliked: bad, or something in it hurt.
fn opinions(check: Check, judged: &[Judged], listeners: &[Listener]) -> Vec<(f64, bool)> {
    let figure = |verdict: &Verdict| verdict.line(check).and_then(|l| l.figure);
    let one = |verdict: &Verdict, said: Opinion| figure(verdict).map(|f| (f, !said.good || said.hurt));
    listeners.iter().flat_map(|l| judged.iter().filter_map(|j| Some((j, l.answers.get(&j.name)?))))
        .flat_map(|(j, answer)| [one(&j.ours, answer.ours), one(&j.plain, answer.plain)]).flatten().collect()
}

fn over(opinions: &[(f64, bool)], limit: f64) -> Parted {
    let count = |disliked: bool| opinions.iter().filter(|o| o.0 > limit && o.1 == disliked).count();
    Parted { limit, disliked: count(true), liked: count(false) }
}

/// The limit between two figures that parts the opinions best. None when there are too few, or when those who
/// disliked a clip did not do so for this.
fn best(opinions: &[(f64, bool)]) -> Option<Parted> {
    let disliked = opinions.iter().filter(|o| o.1).count();
    let liked = opinions.len() - disliked;
    if disliked.min(liked) < OPINIONS_LEAST { return None; }
    let apart = |p: &Parted| p.disliked as f64 / disliked as f64 - p.liked as f64 / liked as f64;
    let mut figures: Vec<f64> = opinions.iter().map(|o| o.0).collect();
    figures.sort_by(f64::total_cmp);
    figures.dedup();
    let all = figures.windows(2).map(|w| over(opinions, (w[0] + w[1]) / 2.0));
    all.max_by(|a, b| apart(a).total_cmp(&apart(b))).filter(|p| apart(p) >= APART_LEAST)
}

/// A table with the figures of every clip, and a line for each check with the limit of today and the one that the
/// answers speak for.
pub fn report(judged: &[Judged], listeners: &[Listener]) -> String {
    // The checks with a recogniser are there only when one was asked.
    let asked = |check: &Check| judged.iter().any(|j| j.ours.line(*check).is_some());
    let checks: Vec<Check> = Check::ALL.into_iter().chain([Check::Understood, Check::Sentence]).filter(asked).collect();
    let mut out = String::from("clip\tmade by");
    for check in &checks { let _ = write!(out, "\t{} ({})", check.name(), check.unit()); }
    out.push('\n');
    for j in judged {
        for (verdict, by) in [(&j.ours, "ours"), (&j.plain, "crossfade")] {
            let _ = write!(out, "{}\t{by}", j.name.replace(char::is_control, "?"));
            for check in &checks {
                let _ = match verdict.line(*check).and_then(|l| l.figure) {
                    Some(figure) => write!(out, "\t{figure:.2}"),
                    None => write!(out, "\t-"),
                };
            }
            out.push('\n');
        }
    }
    out.push('\n');
    for check in checks {
        let opinions = opinions(check, judged, listeners);
        let disliked = opinions.iter().filter(|o| o.1).count();
        let liked = opinions.len() - disliked;
        let now = over(&opinions, check.limit());
        let _ = write!(
            out, "{}: over the limit of {} {} are {} of {disliked} disliked and {} of {liked} liked",
            check.name(), check.limit(), check.unit(), now.disliked, now.liked,
        );
        let _ = match best(&opinions) {
            Some(p) => writeln!(out, "; {:.2} parts them best, with {} and {} over it", p.limit, p.disliked, p.liked),
            None if disliked.min(liked) < OPINIONS_LEAST => writeln!(out, "; too few to say more, {OPINIONS_LEAST} of each are needed"),
            None => writeln!(out, "; no limit parts them"),
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blind::{Answer, Better};
    use crate::{Heading, Line};

    fn verdict(drums: f64, notes: Option<f64>) -> Verdict {
        let lines = Check::ALL.into_iter().map(|check| {
            let figure = match check {
                Check::Drums => Some(drums),
                Check::Notes => notes,
                _ => Some(0.0),
            };
            Line { check, figure, at: None }
        });
        Verdict { heading: Heading { old: 0.0, new: 0.0, both: None }, lines: lines.collect() }
    }

    #[test]
    fn the_limit_that_people_mind_is_found() {
        // The drums of our clips are 5, 10, 15 ms and so on apart, those of the crossfades never. This listener minds
        // more than 27. Half of what hurts is called good all the same: it counts as disliked.
        let (mut judged, mut listener) = (Vec::new(), Listener::default());
        let fine = Opinion { good: true, hurt: false };
        for n in 1..=12 {
            let (name, apart) = (format!("pair {n}"), f64::from(n) * 5.0);
            let ours = if apart > 27.0 { Opinion { good: n % 2 == 0, hurt: true } } else { fine };
            listener.answers.insert(name.clone(), Answer { ours, plain: fine, better: Better::Same });
            judged.push(Judged { name, ours: verdict(apart, None), plain: verdict(0.0, None) });
        }
        // Nobody has heard this one.
        judged.push(Judged { name: "new\u{1b}".into(), ours: verdict(50.0, None), plain: verdict(0.0, None) });
        let found = best(&opinions(Check::Drums, &judged, std::slice::from_ref(&listener))).unwrap();
        assert_eq!(found, Parted { limit: 27.5, disliked: 7, liked: 0 });
        let text = report(&judged, &[listener]);
        assert!(text.contains("drums: over the limit of 40 ms are 4 of 7 disliked and 0 of 17 liked; 27.50 parts them best, with 7 and 0 over it"), "{text}");
        assert!(text.contains("hole: over the limit of 0.1 s are 0 of 7 disliked and 0 of 17 liked; no limit parts them"), "{text}");
        assert!(text.contains("notes: over the limit of 0.2 of 1 are 0 of 0 disliked and 0 of 0 liked; too few"), "{text}");
        // The names of the columns and two rows for each pair; no check that was not made.
        assert_eq!(text.lines().take_while(|l| !l.is_empty()).count(), 27);
        assert!(text.contains("new?\tours\t") && !text.contains("understood"), "{text}");
    }

    #[test]
    fn chance_and_a_few_answers_set_no_limit() {
        let mixed: Vec<(f64, bool)> = (0..40).map(|n| (f64::from(n), n % 2 == 0)).collect();
        assert_eq!(best(&mixed), None);
        let few: Vec<(f64, bool)> = (0..40).map(|n| (f64::from(n), n >= 36)).collect();
        assert_eq!(best(&few), None);
        assert_eq!(best(&[]), None);
    }
}
