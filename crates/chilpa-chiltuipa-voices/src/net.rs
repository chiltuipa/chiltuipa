//! The model, calculated. It is a MobileNetV3 that looks at the spectrum and keeps the time: 1000 spectra of 10 s go
//! in, 250 answers come out. Only what this one model needs is here, so no library for models is needed.
use crate::archive::Archive;
use crate::spectrum::BANDS;
use crate::Result;

/// The kinds of sound the model knows by name; of these the voices are used.
const KINDS: usize = 447;
/// Singing (all, male, female, child, made by a machine), rapping, choir, chant, humming, yodelling; speech (all,
/// male, female, child, by a machine), conversation, narration, whispering, babble; shout, yell, scream, children
/// shouting, laughter, a crowd.
const VOICES: [usize; 25] = [
    327, 237, 156, 77, 373, 292, 85, 73, 212, 444, 353, 238, 157, 78, 354, 103, 254, 424, 206, 321, 442, 316, 80, 229, 114,
];

#[derive(Clone, Copy)]
enum Bend {
    None,
    /// Nothing below zero.
    Cut,
    /// The same with a soft corner.
    Soft,
}

/// Channels of `high` bands and `wide` moments, one after the other.
struct Map {
    high: usize,
    wide: usize,
    data: Vec<f32>,
}

/// A block of the model: channels inside and going out, size of the filter, steps in frequency and time, whether it
/// weighs its channels, and its bend.
type Block = (usize, usize, usize, usize, usize, bool, Bend);
const BLOCKS: [Block; 15] = [
    (16, 16, 3, 1, 1, false, Bend::Cut),
    (64, 24, 3, 2, 2, false, Bend::Cut),
    (72, 24, 3, 2, 1, false, Bend::Cut),
    (72, 40, 5, 1, 1, true, Bend::Cut),
    (120, 40, 5, 1, 1, true, Bend::Cut),
    (120, 40, 5, 2, 1, true, Bend::Cut),
    (240, 80, 3, 1, 1, false, Bend::Soft),
    (200, 80, 3, 2, 1, false, Bend::Soft),
    (184, 80, 3, 1, 1, false, Bend::Soft),
    (184, 80, 3, 1, 1, false, Bend::Soft),
    (480, 112, 3, 2, 1, true, Bend::Soft),
    (672, 112, 3, 1, 1, true, Bend::Soft),
    (672, 160, 5, 1, 1, true, Bend::Soft),
    (960, 160, 5, 1, 1, true, Bend::Soft),
    (960, 160, 5, 2, 1, true, Bend::Soft),
];
const FIRST: usize = 16;
const LAST: usize = 960;

enum Layer {
    Mix(Mix),
    Filter(Filter),
    Weigh(Weigh),
    /// Keeps what comes in, for the next `Add`.
    Keep,
    Add,
}

pub(crate) struct Net {
    layers: Vec<Layer>,
    /// For each of the [`VOICES`] its weights and what is added.
    answers: Vec<(Vec<f32>, f32)>,
}

impl Net {
    pub fn read(file: &mut Archive) -> Result<Net> {
        let mut layers = vec![Layer::Filter(Filter::read(file, FIRST, 3, (2, 2), Bend::Soft)?)];
        let mut channels = FIRST;
        for (inside, out, size, down, along, weighs, bend) in BLOCKS {
            let adds = down == 1 && along == 1 && channels == out;
            if adds { layers.push(Layer::Keep); }
            if inside != channels { layers.push(Layer::Mix(Mix::read(file, channels, inside, bend)?)); }
            layers.push(Layer::Filter(Filter::read(file, inside, size, (down, along), bend)?));
            if weighs { layers.push(Layer::Weigh(Weigh::read(file, inside)?)); }
            layers.push(Layer::Mix(Mix::read(file, inside, out, Bend::None)?));
            if adds { layers.push(Layer::Add); }
            channels = out;
        }
        layers.push(Layer::Mix(Mix::read(file, channels, LAST, Bend::Soft)?));
        let (weights, plus) = (file.take(KINDS * LAST)?, file.take(KINDS)?);
        let answers = VOICES.iter().map(|k| (weights[k * LAST..(k + 1) * LAST].to_vec(), plus[*k])).collect();
        Ok(Net { layers, answers })
    }

    /// How surely somebody is heard, for each four spectra: the logarithm of the odds that at least one of the
    /// [`VOICES`] is there.
    pub fn run(&self, bands: Vec<f32>) -> Vec<f32> {
        let mut map = Map { high: BANDS, wide: bands.len() / BANDS, data: bands };
        let mut kept = Vec::new();
        for layer in &self.layers {
            match layer {
                Layer::Mix(mix) => map = mix.run(&map),
                Layer::Filter(filter) => map = filter.run(&map),
                Layer::Weigh(weigh) => weigh.run(&mut map),
                Layer::Keep => kept.clone_from(&map.data),
                Layer::Add => map.data.iter_mut().zip(&kept).for_each(|(a, b)| *a += b),
            }
        }
        // The bands have become one.
        let mut nobody = vec![1.0f32; map.wide];
        for (weights, plus) in &self.answers {
            let mut sum = vec![*plus; map.wide];
            for (w, moments) in weights.iter().zip(map.data.chunks_exact(map.wide)) { add(&mut sum, *w, moments); }
            nobody.iter_mut().zip(sum).for_each(|(n, s)| *n *= 1.0 / (1.0 + s.exp()));
        }
        nobody.into_iter().map(|n| ((1.0 - n + 1e-4) / (n + 1e-4)).ln()).collect()
    }
}

/// Weights and what is added, with the normalisation of the original already in them.
fn normalised(file: &mut Archive, weights: usize, out: usize) -> Result<(Vec<f32>, Vec<f32>)> {
    let mut weights = file.take(weights)?;
    let (gain, mut plus, mean, spread) = (file.take(out)?, file.take(out)?, file.take(out)?, file.take(out)?);
    file.skip(8)?;
    let each = weights.len() / out;
    for (c, w) in weights.chunks_exact_mut(each).enumerate() {
        let gain = gain[c] / (spread[c] + 1e-3).sqrt();
        w.iter_mut().for_each(|w| *w *= gain);
        plus[c] -= mean[c] * gain;
    }
    Ok((weights, plus))
}

fn bend(values: &mut [f32], bend: Bend) {
    match bend {
        Bend::None => {}
        Bend::Cut => values.iter_mut().for_each(|v| *v = v.max(0.0)),
        Bend::Soft => values.iter_mut().for_each(|v| *v *= (*v + 3.0).clamp(0.0, 6.0) * (1.0 / 6.0)),
    }
}

fn add(sum: &mut [f32], weight: f32, values: &[f32]) { sum.iter_mut().zip(values).for_each(|(s, v)| *s += weight * v); }

/// Moments and channels calculated at once. Eight and four are what the registers of any x86-64 and ARM hold.
const MOMENTS: usize = 8;
const ROWS: usize = 4;

/// Every channel out of all channels, at each place by itself.
struct Mix {
    /// For each [`ROWS`] channels that go out: the weights of all that come in, side by side.
    weights: Vec<[f32; ROWS]>,
    plus: Vec<f32>,
    channels: usize,
    bend: Bend,
}

impl Mix {
    fn read(file: &mut Archive, channels: usize, out: usize, bend: Bend) -> Result<Mix> {
        let (flat, plus) = normalised(file, channels * out, out)?;
        // Every number of channels here is a multiple of ROWS.
        let weights = (0..out / ROWS)
            .flat_map(|g| (0..channels).map(move |c| (g, c)))
            .map(|(g, c)| core::array::from_fn(|r| flat[(g * ROWS + r) * channels + c]))
            .collect();
        Ok(Mix { weights, plus, channels, bend })
    }

    fn run(&self, map: &Map) -> Map {
        let places = map.high * map.wide;
        let mut data = vec![0.0; self.plus.len() * places];
        let mut tile = vec![[0.0f32; MOMENTS]; self.channels];
        for at in (0..places).step_by(MOMENTS) {
            let count = MOMENTS.min(places - at);
            for (t, channel) in tile.iter_mut().zip(map.data.chunks_exact(places)) { t[..count].copy_from_slice(&channel[at..at + count]); }
            for (g, weights) in self.weights.chunks_exact(self.channels).enumerate() {
                let mut sums = [[0.0f32; MOMENTS]; ROWS];
                for (weights, values) in weights.iter().zip(&tile) {
                    for (sum, w) in sums.iter_mut().zip(weights) {
                        for (s, v) in sum.iter_mut().zip(values) { *s += w * v; }
                    }
                }
                for (r, sum) in sums.iter().enumerate() {
                    let begin = (g * ROWS + r) * places + at;
                    let plus = self.plus[g * ROWS + r];
                    for (d, s) in data[begin..begin + count].iter_mut().zip(sum) { *d = s + plus; }
                }
            }
        }
        bend(&mut data, self.bend);
        Map { data, ..*map }
    }
}

/// Every channel by itself, each place from its neighbours in frequency and time.
struct Filter {
    weights: Vec<f32>,
    plus: Vec<f32>,
    size: usize,
    /// How many bands and moments it moves on.
    step: (usize, usize),
    bend: Bend,
}

impl Filter {
    fn read(file: &mut Archive, channels: usize, size: usize, step: (usize, usize), bend: Bend) -> Result<Filter> {
        let (weights, plus) = normalised(file, channels * size * size, channels)?;
        Ok(Filter { weights, plus, size, step, bend })
    }

    fn run(&self, map: &Map) -> Map {
        let (size, side) = (self.size, self.size / 2);
        let (high, wide) = (map.high.div_ceil(self.step.0), map.wide.div_ceil(self.step.1));
        let mut data = vec![0.0; self.plus.len() * high * wide];
        // The first layer makes all its channels out of the one there is.
        let from = map.data.chunks_exact(map.high * map.wide).cycle();
        for (((out, channel), weights), plus) in data.chunks_exact_mut(high * wide).zip(from).zip(self.weights.chunks_exact(size * size)).zip(&self.plus) {
            for (band, out) in out.chunks_exact_mut(wide).enumerate() {
                out.fill(*plus);
                for (k, weights) in weights.chunks_exact(size).enumerate() {
                    let Some(row) = (band * self.step.0 + k).checked_sub(side).filter(|r| *r < map.high) else { continue };
                    let row = &channel[row * map.wide..(row + 1) * map.wide];
                    for (k, w) in weights.iter().enumerate() {
                        // Outside the piece there is nothing.
                        let skip = side.saturating_sub(k).div_ceil(self.step.1);
                        let first = skip * self.step.1 + k - side;
                        if skip >= wide || first >= row.len() { continue; }
                        if self.step.1 == 1 { add(&mut out[skip..], *w, &row[first..]); }
                        else { out[skip..].iter_mut().zip(row[first..].iter().step_by(self.step.1)).for_each(|(o, v)| *o += w * v); }
                    }
                }
            }
        }
        bend(&mut data, self.bend);
        Map { high, wide, data }
    }
}

/// Makes channels stronger or weaker, by what all of them hold in the whole piece.
struct Weigh {
    inward: (Vec<f32>, Vec<f32>),
    outward: (Vec<f32>, Vec<f32>),
}

impl Weigh {
    fn read(file: &mut Archive, channels: usize) -> Result<Weigh> {
        // A quarter, as a multiple of 8. The rule rounds to the nearest one, but never down by more than a tenth.
        let quarter = channels / 4;
        let rounded = ((quarter + 4) / 8 * 8).max(8);
        let few = if rounded * 10 < quarter * 9 { rounded + 8 } else { rounded };
        Ok(Weigh {
            inward: (file.take(channels * few)?, file.take(few)?),
            outward: (file.take(few * channels)?, file.take(channels)?),
        })
    }

    fn run(&self, map: &mut Map) {
        let places = map.high * map.wide;
        let means: Vec<f32> = map.data.chunks_exact(places).map(|c| (c.iter().map(|v| f64::from(*v)).sum::<f64>() / places as f64) as f32).collect();
        let mut few = lines(&self.inward, &means);
        bend(&mut few, Bend::Cut);
        for (channel, w) in map.data.chunks_exact_mut(places).zip(lines(&self.outward, &few)) {
            let gain = 1.0 / (1.0 + (-w).exp());
            channel.iter_mut().for_each(|v| *v *= gain);
        }
    }
}

fn lines((weights, plus): &(Vec<f32>, Vec<f32>), values: &[f32]) -> Vec<f32> {
    weights.chunks_exact(values.len()).zip(plus).map(|(w, p)| p + w.iter().zip(values).map(|(w, v)| w * v).sum::<f32>()).collect()
}
