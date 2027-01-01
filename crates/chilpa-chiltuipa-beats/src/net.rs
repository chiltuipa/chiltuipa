//! The model, calculated: the small network of Beat This! (Foscarin, Schlüter and Widmer, 2024; MIT). The spectrum of
//! 30 s goes in, and for each fiftieth of a second two numbers come out, one for a beat and one for the first beat of
//! a bar. Only what this one network needs is here, so no library for networks is needed.
use crate::archive::Archive;
use crate::mel::BANDS;
use crate::model::Answer;
use crate::Result;

/// Numbers calculated at once: what the registers of any x86-64 and 64-bit ARM hold.
const WIDE: usize = 8;
const ROWS: usize = 4;
/// Numbers of one head of attention.
const HEAD: usize = 32;
/// What goes through the main layers for each moment.
const MAIN: usize = 128;
const LAYERS: usize = 6;

/// What is known at each place: `size` numbers for every moment of the first band, then of the next.
struct Map {
    bands: usize,
    moments: usize,
    size: usize,
    data: Vec<f32>,
}

impl Map {
    /// Moments become bands and bands moments.
    fn turned(&self) -> Map {
        let mut data = Vec::with_capacity(self.data.len());
        for moment in 0..self.moments {
            for band in 0..self.bands { data.extend_from_slice(self.at(band, moment)); }
        }
        Map { bands: self.moments, moments: self.bands, size: self.size, data }
    }

    fn at(&self, band: usize, moment: usize) -> &[f32] { &self.data[(band * self.moments + moment) * self.size..][..self.size] }
}

pub(crate) struct Net {
    /// For each band of the spectrum a gain and what is added.
    level: Vec<(f32, f32)>,
    stem: Fold,
    blocks: Vec<(Layer, Layer, Fold)>,
    flat: Fold,
    layers: Vec<Layer>,
    gamma: Vec<f32>,
    answers: Linear,
    /// How fast each pair of a head turns with time.
    speeds: Vec<f32>,
}

impl Net {
    pub fn read(file: &mut Archive) -> Result<Net> {
        let level = normal(file, BANDS)?;
        let stem = Fold::read(file, 1, 32, 4)?;
        let speeds = file.take(HEAD / 2)?;
        let mut blocks = Vec::new();
        for size in [32, 64, 128] { blocks.push((Layer::read(file, size)?, Layer::read(file, size)?, Fold::read(file, size, size * 2, 2)?)); }
        let flat = Fold::flat(file, 256, MAIN, 4)?;
        let layers = (0..LAYERS).map(|_| Layer::read(file, MAIN)).collect::<Result<_>>()?;
        let gamma = file.take(MAIN)?;
        let answers = Linear::read(file, MAIN, 2)?;
        Ok(Net { level, stem, blocks, flat, layers, gamma, answers, speeds })
    }

    /// For each moment how surely there is a beat, and the first beat of a bar: the logarithm of the odds.
    pub fn run(&self, spectrum: &[f32]) -> Vec<Answer> {
        let moments = spectrum.len() / BANDS;
        let turns = Turns::new(&self.speeds, moments.max(BANDS / 4));
        let data = self.level.iter().enumerate()
            .flat_map(|(band, (gain, plus))| spectrum.iter().skip(band).step_by(BANDS).map(move |s| s * gain + plus))
            .collect();
        let mut map = self.stem.run(&Map { bands: BANDS, moments, size: 1, data });
        bend(&mut map.data);
        for (across, along, fold) in &self.blocks {
            let mut turned = map.turned();
            across.run(&mut turned, &turns);
            map = turned.turned();
            along.run(&mut map, &turns);
            map = fold.run(&map);
            bend(&mut map.data);
        }
        map = self.flat.run(&map);
        for layer in &self.layers { layer.run(&mut map, &turns); }
        let answers = self.answers.run(&normed(&map.data, &self.gamma));
        // A first beat is a beat, so its number counts for both.
        answers.as_chunks::<2>().0.iter().map(|[beat, first]| Answer { beat: f64::from(beat + first), first: f64::from(*first) }).collect()
    }
}

/// The normalisation of the original: for each of `count` a gain, and what is added after it.
fn normal(file: &mut Archive, count: usize) -> Result<Vec<(f32, f32)>> {
    let (gain, plus, mean, spread) = (file.take(count)?, file.take(count)?, file.take(count)?, file.take(count)?);
    file.skip(8)?;
    Ok((0..count).map(|i| { let gain = gain[i] / (spread[i] + 1e-5).sqrt(); (gain, plus[i] - mean[i] * gain) }).collect())
}

/// Every number that goes out from all that come in.
struct Linear {
    /// For each [`WIDE`] numbers going out: the weights of all that come in, side by side.
    weights: Vec<[f32; WIDE]>,
    plus: Vec<f32>,
    inputs: usize,
}

impl Linear {
    /// `flat` has the weights of the first number going out, then of the second.
    fn new(flat: &[f32], plus: Vec<f32>) -> Linear {
        let inputs = flat.len() / plus.len();
        let weights = (0..plus.len()).step_by(WIDE)
            .flat_map(|out| (0..inputs).map(move |i| core::array::from_fn(|k| flat.get((out + k) * inputs + i).copied().unwrap_or(0.0))))
            .collect();
        Linear { weights, plus, inputs }
    }

    fn read(file: &mut Archive, inputs: usize, out: usize) -> Result<Linear> { Ok(Linear::new(&file.take(inputs * out)?, file.take(out)?)) }

    fn without_plus(file: &mut Archive, inputs: usize, out: usize) -> Result<Linear> { Ok(Linear::new(&file.take(inputs * out)?, vec![0.0; out])) }

    fn run(&self, values: &[f32]) -> Vec<f32> {
        let (count, size) = (values.len() / self.inputs, self.plus.len());
        let mut out = vec![0.0; count * size];
        for (rows, out) in values.chunks(ROWS * self.inputs).zip(out.chunks_mut(ROWS * size)) {
            for (panel, weights) in self.weights.chunks_exact(self.inputs).enumerate() {
                let sums = sums(rows, self.inputs, weights);
                for (out, sum) in out.chunks_exact_mut(size).zip(&sums) {
                    let from = panel * WIDE;
                    for ((o, s), p) in out[from..].iter_mut().zip(sum).zip(&self.plus[from..]) { *o = s + p; }
                }
            }
        }
        out
    }
}

/// Up to [`ROWS`] rows of `length` numbers, each times a panel of as many rows.
fn sums(rows: &[f32], length: usize, panel: &[[f32; WIDE]]) -> [[f32; WIDE]; ROWS] {
    let last = rows.len() / length - 1;
    let [a, b, c, d]: [&[f32]; ROWS] = core::array::from_fn(|r| &rows[r.min(last) * length..][..length]);
    // Four sums of their own, not one table: so they stay in registers. Nearly all the time is spent here.
    let (mut sa, mut sb, mut sc, mut sd) = ([0.0; WIDE], [0.0; WIDE], [0.0; WIDE], [0.0; WIDE]);
    for ((((weights, a), b), c), d) in panel[..length].iter().zip(a).zip(b).zip(c).zip(d) {
        for k in 0..WIDE {
            sa[k] += a * weights[k];
            sb[k] += b * weights[k];
            sc[k] += c * weights[k];
            sd[k] += d * weights[k];
        }
    }
    [sa, sb, sc, sd]
}

/// Some neighbouring bands become one, seen together with the moment before and after.
struct Fold {
    linear: Linear,
    bands: usize,
    /// Moments on each side.
    side: usize,
}

impl Fold {
    fn read(file: &mut Archive, size: usize, out: usize, bands: usize) -> Result<Fold> {
        let mut flat = file.take(size * bands * 3 * out)?;
        let level = normal(file, out)?;
        let each = flat.len() / out;
        for (weights, (gain, _)) in flat.chunks_exact_mut(each).zip(&level) { weights.iter_mut().for_each(|w| *w *= gain); }
        Ok(Fold::new(&flat, level.into_iter().map(|l| l.1).collect(), size, bands, 1))
    }

    /// All bands that are left become one, without the neighbours in time.
    fn flat(file: &mut Archive, size: usize, out: usize, bands: usize) -> Result<Fold> {
        Ok(Fold::new(&file.take(size * bands * out)?, file.take(out)?, size, bands, 0))
    }

    /// The file has the weights of a number for all bands and moments together; here a place has its numbers together.
    fn new(flat: &[f32], plus: Vec<f32>, size: usize, bands: usize, side: usize) -> Fold {
        let places = bands * (2 * side + 1);
        let ordered: Vec<f32> = flat.chunks_exact(size * places)
            .flat_map(|out| (0..places).flat_map(move |p| out.iter().skip(p).step_by(places).copied()))
            .collect();
        Fold { linear: Linear::new(&ordered, plus), bands, side }
    }

    fn run(&self, map: &Map) -> Map {
        let bands = map.bands / self.bands;
        let (inputs, size) = (self.linear.inputs, self.linear.plus.len());
        let mut data = Vec::with_capacity(bands * map.moments * size);
        let mut seen = vec![0.0; inputs * map.moments];
        for band in 0..bands {
            seen.fill(0.0);
            for (moment, seen) in seen.chunks_exact_mut(inputs).enumerate() {
                for (place, seen) in seen.chunks_exact_mut(map.size).enumerate() {
                    let (down, along) = (place / (2 * self.side + 1), place % (2 * self.side + 1));
                    // Before the beginning and behind the end there is nothing.
                    let Some(moment) = (moment + along).checked_sub(self.side).filter(|m| *m < map.moments) else { continue };
                    seen.copy_from_slice(map.at(band * self.bands + down, moment));
                }
            }
            data.extend(self.linear.run(&seen));
        }
        Map { bands, moments: map.moments, size, data }
    }
}

/// Every moment looks at all moments of its band, and then thinks for itself.
struct Layer {
    /// The three parts of attention: what is asked, what is offered, and what is told.
    gamma: Vec<f32>,
    parts: Linear,
    gates: Linear,
    out: Linear,
    inner: Vec<f32>,
    wide: Linear,
    narrow: Linear,
}

impl Layer {
    fn read(file: &mut Archive, size: usize) -> Result<Layer> {
        Ok(Layer {
            gamma: file.take(size)?,
            parts: Linear::without_plus(file, size, 3 * size)?,
            gates: Linear::read(file, size, size / HEAD)?,
            out: Linear::without_plus(file, size, size)?,
            inner: file.take(size)?,
            wide: Linear::read(file, size, 4 * size)?,
            narrow: Linear::read(file, 4 * size, size)?,
        })
    }

    fn run(&self, map: &mut Map, turns: &Turns) {
        for band in map.data.chunks_exact_mut(map.moments * map.size) {
            add(band, &self.out.run(&self.look(&normed(band, &self.gamma), map.size, turns)));
            let mut wide = self.wide.run(&normed(band, &self.inner));
            bend(&mut wide);
            add(band, &self.narrow.run(&wide));
        }
    }

    fn look(&self, values: &[f32], size: usize, turns: &Turns) -> Vec<f32> {
        let count = values.len() / size;
        let mut parts = self.parts.run(values);
        for (moment, parts) in parts.chunks_exact_mut(3 * size).enumerate() {
            for head in parts[..2 * size].as_chunks_mut::<HEAD>().0 { turns.turn(moment, head); }
        }
        let gates = self.gates.run(values);
        let part = |which: usize, head: usize, moment: usize| &parts[(moment * 3 + which) * size + head * HEAD..][..HEAD];
        let mut out = vec![0.0; values.len()];
        let panels = count.div_ceil(WIDE);
        let mut offered = vec![[0.0; WIDE]; panels * HEAD];
        let mut told = vec![[0.0; WIDE]; HEAD / WIDE * count];
        let mut asked = Vec::with_capacity(ROWS * HEAD);
        let mut weights = vec![0.0; ROWS * panels * WIDE];
        for head in 0..size / HEAD {
            for moment in 0..count {
                for (i, k) in part(1, head, moment).iter().enumerate() { offered[moment / WIDE * HEAD + i][moment % WIDE] = *k; }
                for (i, v) in part(2, head, moment).as_chunks::<WIDE>().0.iter().enumerate() { told[i * count + moment] = *v; }
            }
            for from in (0..count).step_by(ROWS) {
                let rows = ROWS.min(count - from);
                asked.clear();
                (from..from + rows).for_each(|moment| asked.extend_from_slice(part(0, head, moment)));
                for (p, panel) in offered.as_chunks::<HEAD>().0.iter().enumerate() {
                    for (r, sum) in sums(&asked, HEAD, panel).iter().take(rows).enumerate() { weights[r * count.next_multiple_of(WIDE) + p * WIDE..][..WIDE].copy_from_slice(sum); }
                }
                // The rows stand one after the other without the fill behind the last moment.
                for r in 0..rows {
                    let at = r * count.next_multiple_of(WIDE);
                    share(&mut weights[at..at + count]);
                    weights.copy_within(at..at + count, r * count);
                }
                for (p, panel) in told.chunks_exact(count).enumerate() {
                    for (r, sum) in sums(&weights[..rows * count], count, panel).iter().take(rows).enumerate() {
                        let gate = 1.0 / (1.0 + power(-gates[(from + r) * (size / HEAD) + head]));
                        let out = &mut out[(from + r) * size + head * HEAD + p * WIDE..][..WIDE];
                        for (o, s) in out.iter_mut().zip(sum) { *o = s * gate; }
                    }
                }
            }
        }
        out
    }
}

/// How far each pair of numbers is turned at each moment, so that distances in time can be seen.
struct Turns(Vec<[(f32, f32); HEAD / 2]>);

impl Turns {
    fn new(speeds: &[f32], moments: usize) -> Turns {
        let turn = |moment: usize, pair: usize| { let (sin, cos) = (moment as f32 * speeds[pair]).sin_cos(); (cos, sin) };
        Turns((0..moments).map(|m| core::array::from_fn(|p| turn(m, p))).collect())
    }

    fn turn(&self, moment: usize, head: &mut [f32; HEAD]) {
        for (pair, (cos, sin)) in head.as_chunks_mut::<2>().0.iter_mut().zip(&self.0[moment]) {
            *pair = [pair[0] * cos - pair[1] * sin, pair[1] * cos + pair[0] * sin];
        }
    }
}

fn add(sum: &mut [f32], values: &[f32]) { sum.iter_mut().zip(values).for_each(|(s, v)| *s += v); }

/// Every place at the same loudness, then each number times its gain.
fn normed(values: &[f32], gamma: &[f32]) -> Vec<f32> {
    let mut out = values.to_vec();
    for place in out.chunks_exact_mut(gamma.len()) {
        let size = place.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
        let gain = (gamma.len() as f32).sqrt() / size;
        place.iter_mut().zip(gamma).for_each(|(v, g)| *v *= gain * g);
    }
    out
}

/// `e^x` for numbers up to 80, right to a few parts in ten million. The one of the system is not calculated for many numbers at once, and is not the same everywhere.
fn power(x: f32) -> f32 {
    /// Adding it leaves the whole number in the lowest bits.
    const WHOLE: f32 = 12_582_912.0;
    let x = x.clamp(-80.0, 80.0);
    let moved = x * core::f32::consts::LOG2_E + WHOLE;
    let whole = moved - WHOLE;
    let rest = x - whole * 0.693_359_4 + whole * 2.121_944_4e-4;
    let part = 1.0 + rest * (1.0 + rest * (0.5 + rest * (0.166_666_67 + rest * (0.041_666_67 + rest * (0.008_333_33 + rest * 0.001_388_89)))));
    part * f32::from_bits(moved.to_bits().wrapping_add(127) << 23)
}

/// The scores of a row become shares that add up to 1.
fn share(scores: &mut [f32]) {
    let scale = 1.0 / (HEAD as f32).sqrt();
    let most = together(scores, f32::MIN, |a, b| if b > a { b } else { a });
    scores.iter_mut().for_each(|s| *s = power((*s - most) * scale));
    let gain = 1.0 / together(scores, 0.0, |a, b| a + b);
    scores.iter_mut().for_each(|s| *s *= gain);
}

/// All values made one, in [`WIDE`] lanes side by side.
fn together(values: &[f32], start: f32, two: impl Fn(f32, f32) -> f32) -> f32 {
    let (rows, rest) = values.as_chunks::<WIDE>();
    let mut lanes = [start; WIDE];
    for row in rows {
        for (lane, v) in lanes.iter_mut().zip(row) { *lane = two(*lane, *v); }
    }
    lanes.iter().chain(rest).fold(start, |a, b| two(a, *b))
}

/// Each number times the share of a bell curve that lies below it (GELU; the curve after Abramowitz and Stegun, 7.1.26).
fn bend(values: &mut [f32]) {
    for v in values {
        let x = v.abs() * core::f32::consts::FRAC_1_SQRT_2;
        let t = 1.0 / (1.0 + 0.327_591_1 * x);
        let tail = t * (0.254_829_6 + t * (-0.284_496_74 + t * (1.421_413_8 + t * (-1.453_152 + t * 1.061_405_4)))) * power(-x * x);
        *v = 0.5 * (*v + v.abs() * (1.0 - tail));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_power_is_the_one_of_the_library() {
        for i in -8_000..=8_000 {
            let x = i as f32 / 100.0;
            assert!((power(x) / x.exp() - 1.0).abs() < 1e-5, "{x}: {} and {}", power(x), x.exp());
        }
    }

    #[test]
    fn the_bend_follows_the_bell_curve() {
        // x times the share of the bell curve below x.
        let mut values = [-3.0, -1.0, 0.0, 0.5, 1.0, 3.0];
        bend(&mut values);
        for (v, want) in values.iter().zip([-0.004_049_7, -0.158_655_25, 0.0, 0.345_731_23, 0.841_344_8, 2.995_950_3]) { assert!((v - want).abs() < 1e-6, "{v} and {want}"); }
    }
}
