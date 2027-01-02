//! The model, calculated: the small network of Beat This! (Foscarin, Schlüter and Widmer, 2024; MIT). The spectrum of
//! 30 s goes in, and for each fiftieth of a second two numbers come out, one for a beat and one for the first beat of
//! a bar. Uses `rten-gemm` for runtime SIMD dispatch (AVX-512 / AVX2+FMA on x86-64, NEON on aarch64, pure-Rust
//! fallback elsewhere), `rten-vecmath` for SIMD softmax and GELU, and `rayon::in_place_scope` inside a per-call
//! scoped thread pool for bounded-memory, deterministic multi-core execution.
use crate::archive::Archive;
use crate::gemm::MatMul;
use crate::mel::BANDS;
use crate::model::Answer;
use crate::Result;
use rten_gemm::PackedBMatrix;
use rten_simd::{SimdOp, SimdUnaryOp};
use rten_vecmath::{Erf, Softmax};

/// Numbers calculated together in SIMD-friendly loops.
const WIDE: usize = 8;
/// Numbers of one head of attention.
const HEAD: usize = 32;
/// What goes through the main layers for each moment.
const MAIN: usize = 128;
const LAYERS: usize = 6;
/// Query rows processed per blocked attention tile (32 * 1500 * 4 B = 192 KB per thread).
const ATTN_ROWS: usize = 128;
/// Bands batched together in `across` layers to keep scratch memory under ~5 MB.
const ACROSS_BATCH: usize = 256;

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
        let mut data = vec![0.0f32; self.data.len()];
        let (bands, moments, size) = (self.bands, self.moments, self.size);
        for band in 0..bands {
            for moment in 0..moments {
                let src = &self.data[(band * moments + moment) * size..][..size];
                let dst = &mut data[(moment * bands + band) * size..][..size];
                dst.copy_from_slice(src);
            }
        }
        Map { bands: moments, moments: bands, size, data }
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
    matmul: MatMul,
}

impl Net {
    pub fn read(file: &mut Archive) -> Result<Net> {
        let matmul = MatMul::new();
        let level = normal(file, BANDS)?;
        let stem = Fold::read(file, 1, 32, 4, &matmul)?;
        let speeds = file.take(HEAD / 2)?;
        let mut blocks = Vec::new();
        for size in [32, 64, 128] {
            blocks.push((
                Layer::read(file, size, &matmul)?,
                Layer::read(file, size, &matmul)?,
                Fold::read(file, size, size * 2, 2, &matmul)?,
            ));
        }
        let flat = Fold::flat(file, 256, MAIN, 4, &matmul)?;
        let layers = (0..LAYERS).map(|_| Layer::read(file, MAIN, &matmul)).collect::<Result<_>>()?;
        let gamma = file.take(MAIN)?;
        let answers = Linear::read(file, MAIN, 2, &matmul)?;
        Ok(Net { level, stem, blocks, flat, layers, gamma, answers, speeds, matmul })
    }

    /// For each moment how surely there is a beat, and the first beat of a bar: the logarithm of the odds.
    pub fn run(&self, spectrum: &[f32], threads: usize) -> Result<Vec<Answer>> {
        let threads = threads.clamp(1, 16);
        let moments = spectrum.len() / BANDS;
        let turns = Turns::new(&self.speeds, moments.max(BANDS / 4));
        let mut data = Vec::with_capacity(spectrum.len());
        for (band, &(gain, plus)) in self.level.iter().enumerate() {
            for s in spectrum.iter().skip(band).step_by(BANDS) {
                data.push(s * gain + plus);
            }
        }
        let mut map = self.stem.run(&Map { bands: BANDS, moments, size: 1, data }, threads, &self.matmul)?;
        bend(&mut map.data, threads);
        for (across, along, fold) in &self.blocks {
            let mut turned = map.turned();
            across.run_batched(&mut turned, &turns, threads, &self.matmul)?;
            map = turned.turned();
            along.run_along(&mut map, &turns, threads, &self.matmul)?;
            map = fold.run(&map, threads, &self.matmul)?;
            bend(&mut map.data, threads);
        }
        map = self.flat.run(&map, threads, &self.matmul)?;
        for layer in &self.layers {
            layer.run_along(&mut map, &turns, threads, &self.matmul)?;
        }
        let mut norm_buf = vec![0.0f32; map.data.len()];
        normed_into(&map.data, &self.gamma, &mut norm_buf);
        let mut answers = vec![0.0f32; moments * 2];
        self.answers.run(&norm_buf, &mut answers, &self.matmul)?;
        // A first beat is a beat, so its number counts for both.
        Ok(answers.as_chunks::<2>().0.iter().map(|[beat, first]| Answer { beat: f64::from(beat + first), first: f64::from(*first) }).collect())
    }
}

/// The normalisation of the original: for each of `count` a gain, and what is added after it.
fn normal(file: &mut Archive, count: usize) -> Result<Vec<(f32, f32)>> {
    let (gain, plus, mean, spread) = (file.take(count)?, file.take(count)?, file.take(count)?, file.take(count)?);
    file.skip(8)?;
    Ok((0..count).map(|i| { let gain = gain[i] / (spread[i] + 1e-5).sqrt(); (gain, plus[i] - mean[i] * gain) }).collect())
}

/// Linear layer `out = input * weights + plus`, with `B` prepacked once at load time.
struct Linear {
    packed: PackedBMatrix<f32>,
    plus: Vec<f32>,
    has_plus: bool,
    inputs: usize,
    outputs: usize,
}

impl Linear {
    /// `flat` has the weights of the first output, then the second (`[out, inputs]`).
    fn new(flat: &[f32], plus: Vec<f32>, has_plus: bool, matmul: &MatMul) -> Linear {
        let outputs = plus.len();
        let inputs = flat.len() / outputs;
        let mut weights = vec![0.0f32; inputs * outputs];
        for o in 0..outputs {
            let src = &flat[o * inputs..(o + 1) * inputs];
            for (i, &w) in src.iter().enumerate() {
                weights[i * outputs + o] = w;
            }
        }
        let packed = matmul.prepack_b(inputs, outputs, &weights);
        Linear { packed, plus, has_plus, inputs, outputs }
    }

    fn read(file: &mut Archive, inputs: usize, out: usize, matmul: &MatMul) -> Result<Linear> {
        Ok(Linear::new(&file.take(inputs * out)?, file.take(out)?, true, matmul))
    }

    fn without_plus(file: &mut Archive, inputs: usize, out: usize, matmul: &MatMul) -> Result<Linear> {
        Ok(Linear::new(&file.take(inputs * out)?, vec![0.0; out], false, matmul))
    }

    #[inline]
    fn run(&self, values: &[f32], out: &mut [f32], matmul: &MatMul) -> Result<()> {
        let rows = values.len() / self.inputs;
        let bias = if self.has_plus { Some(self.plus.as_slice()) } else { None };
        matmul.matmul_packed_bias(rows, self.inputs, self.outputs, values, &self.packed, bias, out)
    }
}

/// Some neighbouring bands become one, seen together with the moment before and after.
struct Fold {
    linear: Linear,
    bands: usize,
    /// Moments on each side.
    side: usize,
}

impl Fold {
    fn read(file: &mut Archive, size: usize, out: usize, bands: usize, matmul: &MatMul) -> Result<Fold> {
        let mut flat = file.take(size * bands * 3 * out)?;
        let level = normal(file, out)?;
        let each = flat.len() / out;
        for (weights, (gain, _)) in flat.chunks_exact_mut(each).zip(&level) { weights.iter_mut().for_each(|w| *w *= gain); }
        Ok(Fold::new(&flat, level.into_iter().map(|l| l.1).collect(), size, bands, 1, matmul))
    }

    /// All bands that are left become one, without the neighbours in time.
    fn flat(file: &mut Archive, size: usize, out: usize, bands: usize, matmul: &MatMul) -> Result<Fold> {
        Ok(Fold::new(&file.take(size * bands * out)?, file.take(out)?, size, bands, 0, matmul))
    }

    /// The file has the weights of a number for all bands and moments together; here a place has its numbers together.
    fn new(flat: &[f32], plus: Vec<f32>, size: usize, bands: usize, side: usize, matmul: &MatMul) -> Fold {
        let places = bands * (2 * side + 1);
        let ordered: Vec<f32> = flat.chunks_exact(size * places)
            .flat_map(|out| (0..places).flat_map(move |p| out.iter().skip(p).step_by(places).copied()))
            .collect();
        Fold { linear: Linear::new(&ordered, plus, true, matmul), bands, side }
    }

    fn fill_seen(&self, map: &Map, band: usize, seen: &mut [f32]) {
        let inputs = self.linear.inputs;
        let span = 2 * self.side + 1;
        seen.fill(0.0);
        for (moment, row) in seen.chunks_exact_mut(inputs).enumerate() {
            for (place, slot) in row.chunks_exact_mut(map.size).enumerate() {
                let (down, along) = (place / span, place % span);
                let Some(src_m) = (moment + along).checked_sub(self.side).filter(|m| *m < map.moments) else { continue };
                slot.copy_from_slice(map.at(band * self.bands + down, src_m));
            }
        }
    }

    fn run(&self, map: &Map, threads: usize, matmul: &MatMul) -> Result<Map> {
        let bands = map.bands / self.bands;
        let inputs = self.linear.inputs;
        let size = self.linear.outputs;
        let band_out = map.moments * size;
        let mut data = vec![0.0f32; bands * band_out];
        let nthreads = threads.min(bands).max(1);
        if nthreads <= 1 {
            let mut seen = vec![0.0f32; inputs * map.moments];
            for (band, dst) in data.chunks_exact_mut(band_out).enumerate() {
                self.fill_seen(map, band, &mut seen);
                self.linear.run(&seen, dst, matmul)?;
            }
        } else {
            let per_t = bands.div_ceil(nthreads);
            let mut results: Vec<Result<()>> = vec![Ok(()); nthreads];
            rayon::in_place_scope(|scope| {
                for (t, (chunk, slot)) in data.chunks_mut(per_t * band_out).zip(results.iter_mut()).enumerate() {
                    let b_start = t * per_t;
                    scope.spawn(move |_| {
                        let mut seen = vec![0.0f32; inputs * map.moments];
                        for (local, dst) in chunk.chunks_exact_mut(band_out).enumerate() {
                            self.fill_seen(map, b_start + local, &mut seen);
                            if let Err(err) = self.linear.run(&seen, dst, matmul) {
                                *slot = Err(err);
                                return;
                            }
                        }
                    });
                }
            });
            for res in results {
                res?;
            }
        }
        Ok(Map { bands, moments: map.moments, size, data })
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

/// Reusable scratch buffers for one attention head (keeps allocation minimal).
struct AttnScratch {
    q: Vec<f32>,
    k_t: Vec<f32>,
    v: Vec<f32>,
    scores: Vec<f32>,
    av: Vec<f32>,
}

impl AttnScratch {
    fn new(count: usize) -> Self {
        let rows = ATTN_ROWS.min(count.max(1));
        Self {
            q: vec![0.0f32; rows * HEAD],
            k_t: vec![0.0f32; HEAD * count],
            v: vec![0.0f32; count * HEAD],
            scores: vec![0.0f32; rows * count],
            av: vec![0.0f32; rows * HEAD],
        }
    }
}

impl Layer {
    fn read(file: &mut Archive, size: usize, matmul: &MatMul) -> Result<Layer> {
        Ok(Layer {
            gamma: file.take(size)?,
            parts: Linear::without_plus(file, size, 3 * size, matmul)?,
            gates: Linear::read(file, size, size / HEAD, matmul)?,
            out: Linear::without_plus(file, size, size, matmul)?,
            inner: file.take(size)?,
            wide: Linear::read(file, size, 4 * size, matmul)?,
            narrow: Linear::read(file, 4 * size, size, matmul)?,
        })
    }

    /// Batched path for `across` layers (many short bands, e.g. 1500 × 32/16/8).
    /// Batches up to `ACROSS_BATCH` bands so linear projections run as large GEMMs with small peak RAM.
    fn run_batched(&self, map: &mut Map, turns: &Turns, threads: usize, matmul: &MatMul) -> Result<()> {
        let (seq, size) = (map.moments, map.size);
        let heads = size / HEAD;
        let batch_bands = ACROSS_BATCH.min(map.bands.max(1));
        let max_tokens = batch_bands * seq;
        let mut norm_buf = vec![0.0f32; max_tokens * size];
        let mut parts = vec![0.0f32; max_tokens * 3 * size];
        let mut gates = vec![0.0f32; max_tokens * heads];
        let mut attn_out = vec![0.0f32; max_tokens * size];
        let mut proj = vec![0.0f32; max_tokens * size];
        let mut wide = vec![0.0f32; max_tokens * 4 * size];

        for chunk in map.data.chunks_mut(ACROSS_BATCH * seq * size) {
            let tokens = chunk.len() / size;
            let bands = tokens / seq;
            normed_into(chunk, &self.gamma, &mut norm_buf[..tokens * size]);
            self.parts.run(&norm_buf[..tokens * size], &mut parts[..tokens * 3 * size], matmul)?;
            self.gates.run(&norm_buf[..tokens * size], &mut gates[..tokens * heads], matmul)?;

            let attn_slice = &mut attn_out[..tokens * size];
            let parts_slice = &mut parts[..tokens * 3 * size];
            let gates_slice = &gates[..tokens * heads];
            let nthreads = threads.min(bands).max(1);
            if nthreads <= 1 {
                for b in 0..bands {
                    let p_band = &mut parts_slice[b * seq * 3 * size..(b + 1) * seq * 3 * size];
                    let g_band = &gates_slice[b * seq * heads..(b + 1) * seq * heads];
                    let o_band = &mut attn_slice[b * seq * size..(b + 1) * seq * size];
                    rotate_parts(p_band, size, turns);
                    short_attn_band(p_band, g_band, seq, size, o_band);
                }
            } else {
                let per_t = bands.div_ceil(nthreads);
                rayon::in_place_scope(|scope| {
                    for ((p_sub, g_sub), o_sub) in parts_slice
                        .chunks_mut(per_t * seq * 3 * size)
                        .zip(gates_slice.chunks(per_t * seq * heads))
                        .zip(attn_slice.chunks_mut(per_t * seq * size))
                    {
                        scope.spawn(move |_| {
                            let nb = g_sub.len() / (seq * heads);
                            for b in 0..nb {
                                let p_band = &mut p_sub[b * seq * 3 * size..(b + 1) * seq * 3 * size];
                                let g_band = &g_sub[b * seq * heads..(b + 1) * seq * heads];
                                let o_band = &mut o_sub[b * seq * size..(b + 1) * seq * size];
                                rotate_parts(p_band, size, turns);
                                short_attn_band(p_band, g_band, seq, size, o_band);
                            }
                        });
                    }
                });
            }

            self.out.run(attn_slice, &mut proj[..tokens * size], matmul)?;
            add(chunk, &proj[..tokens * size]);
            normed_into(chunk, &self.inner, &mut norm_buf[..tokens * size]);
            self.wide.run(&norm_buf[..tokens * size], &mut wide[..tokens * 4 * size], matmul)?;
            bend(&mut wide[..tokens * 4 * size], threads);
            self.narrow.run(&wide[..tokens * 4 * size], &mut proj[..tokens * size], matmul)?;
            add(chunk, &proj[..tokens * size]);
        }
        Ok(())
    }

    /// Time-axis path (`along` blocks and final main layers).
    /// Splits bands into `nthreads` chunks so each worker reuses one `BandScratch` (bounded RAM);
    /// parallelizes across heads when `bands == 1`.
    fn run_along(&self, map: &mut Map, turns: &Turns, threads: usize, matmul: &MatMul) -> Result<()> {
        let (bands, count, size) = (map.bands, map.moments, map.size);
        let band_len = count * size;
        if bands >= 2 && threads > 1 {
            let nthreads = threads.min(bands);
            let per_t = bands.div_ceil(nthreads);
            let mut results: Vec<Result<()>> = vec![Ok(()); nthreads];
            rayon::in_place_scope(|scope| {
                for (chunk, slot) in map.data.chunks_mut(per_t * band_len).zip(results.iter_mut()) {
                    scope.spawn(move |_| {
                        let mut scratch = BandScratch::new(count, size);
                        for band in chunk.chunks_exact_mut(band_len) {
                            if let Err(err) = self.run_single_band(band, count, size, turns, &mut scratch, 1, matmul) {
                                *slot = Err(err);
                                return;
                            }
                        }
                    });
                }
            });
            for res in results {
                res?;
            }
            return Ok(());
        }
        let mut scratch = BandScratch::new(count, size);
        for band in map.data.chunks_exact_mut(band_len) {
            self.run_single_band(band, count, size, turns, &mut scratch, threads, matmul)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn run_single_band(
        &self,
        band: &mut [f32],
        count: usize,
        size: usize,
        turns: &Turns,
        s: &mut BandScratch,
        threads: usize,
        matmul: &MatMul,
    ) -> Result<()> {
        let heads = size / HEAD;
        normed_into(band, &self.gamma, &mut s.norm);
        self.parts.run(&s.norm, &mut s.parts, matmul)?;
        rotate_parts(&mut s.parts, size, turns);
        self.gates.run(&s.norm, &mut s.gates, matmul)?;

        if threads > 1 && heads > 1 {
            let mut head_outs: Vec<Vec<f32>> = (0..heads).map(|_| vec![0.0f32; count * HEAD]).collect();
            let mut results: Vec<Result<()>> = vec![Ok(()); heads];
            let parts_ref = &s.parts;
            let gates_ref = &s.gates;
            rayon::in_place_scope(|scope| {
                for ((head, out_h), slot) in head_outs.iter_mut().enumerate().zip(results.iter_mut()) {
                    scope.spawn(move |_| {
                        let mut scratch = AttnScratch::new(count);
                        *slot = attn_head_blocked(parts_ref, gates_ref, head, count, size, heads, &mut scratch, matmul, |row, vals| {
                            out_h[row * HEAD..(row + 1) * HEAD].copy_from_slice(vals);
                        });
                    });
                }
            });
            for res in results {
                res?;
            }
            for (head, out_h) in head_outs.iter().enumerate() {
                for r in 0..count {
                    s.attn_out[r * size + head * HEAD..][..HEAD].copy_from_slice(&out_h[r * HEAD..(r + 1) * HEAD]);
                }
            }
        } else {
            for head in 0..heads {
                attn_head_blocked(&s.parts, &s.gates, head, count, size, heads, &mut s.attn, matmul, |row, vals| {
                    s.attn_out[row * size + head * HEAD..][..HEAD].copy_from_slice(vals);
                })?;
            }
        }

        self.out.run(&s.attn_out, &mut s.proj, matmul)?;
        add(band, &s.proj);
        normed_into(band, &self.inner, &mut s.norm);
        self.wide.run(&s.norm, &mut s.wide, matmul)?;
        bend(&mut s.wide, threads);
        self.narrow.run(&s.wide, &mut s.proj, matmul)?;
        add(band, &s.proj);
        Ok(())
    }
}

struct BandScratch {
    norm: Vec<f32>,
    parts: Vec<f32>,
    gates: Vec<f32>,
    attn_out: Vec<f32>,
    proj: Vec<f32>,
    wide: Vec<f32>,
    attn: AttnScratch,
}

impl BandScratch {
    fn new(count: usize, size: usize) -> Self {
        Self {
            norm: vec![0.0f32; count * size],
            parts: vec![0.0f32; count * 3 * size],
            gates: vec![0.0f32; count * (size / HEAD)],
            attn_out: vec![0.0f32; count * size],
            proj: vec![0.0f32; count * size],
            wide: vec![0.0f32; count * 4 * size],
            attn: AttnScratch::new(count),
        }
    }
}

#[inline]
fn rotate_parts(parts: &mut [f32], size: usize, turns: &Turns) {
    for (moment, row) in parts.chunks_exact_mut(3 * size).enumerate() {
        for head in row[..2 * size].as_chunks_mut::<HEAD>().0 {
            turns.turn(moment, head);
        }
    }
}

/// Fast blocked attention for one head over a long sequence using `rten-gemm`.
/// Fuses `1/sqrt(HEAD)` into QK^T's `alpha` and processes `ATTN_ROWS` query rows at a time
/// so the attention matrix never exceeds ~384 KB per thread.
#[allow(clippy::too_many_arguments)]
fn attn_head_blocked(
    parts: &[f32],
    gates: &[f32],
    head: usize,
    count: usize,
    size: usize,
    heads: usize,
    s: &mut AttnScratch,
    matmul: &MatMul,
    mut write_row: impl FnMut(usize, &[f32]),
) -> Result<()> {
    let stride3 = 3 * size;
    let q_off = head * HEAD;
    let k_off = size + head * HEAD;
    let v_off = 2 * size + head * HEAD;

    // Pack K^T as [HEAD, count] and V as [count, HEAD] for contiguous GEMM reads.
    for m in 0..count {
        let row = &parts[m * stride3..];
        let k = &row[k_off..k_off + HEAD];
        for d in 0..HEAD {
            s.k_t[d * count + m] = k[d];
        }
        s.v[m * HEAD..(m + 1) * HEAD].copy_from_slice(&row[v_off..v_off + HEAD]);
    }

    let scale = 1.0 / (HEAD as f32).sqrt();
    for from in (0..count).step_by(ATTN_ROWS) {
        let rows = ATTN_ROWS.min(count - from);
        for r in 0..rows {
            let src = &parts[(from + r) * stride3 + q_off..][..HEAD];
            s.q[r * HEAD..(r + 1) * HEAD].copy_from_slice(src);
        }
        let scores = &mut s.scores[..rows * count];
        matmul.sgemm_alpha(rows, HEAD, count, scale, &s.q[..rows * HEAD], &s.k_t[..HEAD * count], scores)?;
        for r in 0..rows {
            softmax_unit(&mut scores[r * count..(r + 1) * count]);
        }
        let av = &mut s.av[..rows * HEAD];
        matmul.sgemm_alpha(rows, count, HEAD, 1.0, scores, &s.v[..count * HEAD], av)?;
        for r in 0..rows {
            let gate = 1.0 / (1.0 + power(-gates[(from + r) * heads + head]));
            let row = &mut av[r * HEAD..(r + 1) * HEAD];
            for o in row.iter_mut() {
                *o *= gate;
            }
            write_row(from + r, row);
        }
    }
    Ok(())
}

/// Compact attention for short sequences (`across` layers: seq = 8, 16, or 32) with no heap allocations.
fn short_attn_band(parts: &[f32], gates: &[f32], count: usize, size: usize, out: &mut [f32]) {
    let heads = size / HEAD;
    let stride3 = 3 * size;
    let scale = 1.0 / (HEAD as f32).sqrt();
    let mut scores = [0.0f32; 32];
    debug_assert!(count <= 32);
    for head in 0..heads {
        let q_off = head * HEAD;
        let k_off = size + head * HEAD;
        let v_off = 2 * size + head * HEAD;
        for qi in 0..count {
            let q = &parts[qi * stride3 + q_off..][..HEAD];
            let row = &mut scores[..count];
            for (ki, sc) in row.iter_mut().enumerate() {
                let k = &parts[ki * stride3 + k_off..][..HEAD];
                let mut acc = [0.0f32; 8];
                for d in (0..HEAD).step_by(8) {
                    for l in 0..8 {
                        acc[l] += q[d + l] * k[d + l];
                    }
                }
                *sc = ((acc[0] + acc[1]) + (acc[2] + acc[3]) + (acc[4] + acc[5]) + (acc[6] + acc[7])) * scale;
            }
            softmax_unit(row);
            let mut acc = [0.0f32; HEAD];
            for (ki, &w) in row.iter().enumerate() {
                let v = &parts[ki * stride3 + v_off..][..HEAD];
                for d in 0..HEAD {
                    acc[d] += w * v[d];
                }
            }
            let gate = 1.0 / (1.0 + power(-gates[qi * heads + head]));
            let dst = &mut out[qi * size + head * HEAD..][..HEAD];
            for (o, &a) in dst.iter_mut().zip(&acc) {
                *o = a * gate;
            }
        }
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
        for (pair, &(cos, sin)) in head.as_chunks_mut::<2>().0.iter_mut().zip(&self.0[moment]) {
            *pair = [pair[0] * cos - pair[1] * sin, pair[1] * cos + pair[0] * sin];
        }
    }
}

#[inline]
fn add(sum: &mut [f32], values: &[f32]) {
    let (sc, sr) = sum.as_chunks_mut::<WIDE>();
    let (vc, vr) = values.as_chunks::<WIDE>();
    for (s, v) in sc.iter_mut().zip(vc) {
        for k in 0..WIDE {
            s[k] += v[k];
        }
    }
    for (s, &v) in sr.iter_mut().zip(vr) {
        *s += v;
    }
}

/// Every place at the same loudness, then each number times its gain.
fn normed_into(values: &[f32], gamma: &[f32], out: &mut [f32]) {
    let g_len = gamma.len();
    let sqrt_len = (g_len as f32).sqrt();
    for (src, dst) in values.chunks_exact(g_len).zip(out.chunks_exact_mut(g_len)) {
        let mut sq = [0.0f32; WIDE];
        let (vc, vr) = src.as_chunks::<WIDE>();
        for row in vc {
            for k in 0..WIDE {
                sq[k] += row[k] * row[k];
            }
        }
        let mut sum = (sq[0] + sq[1]) + (sq[2] + sq[3]) + (sq[4] + sq[5]) + (sq[6] + sq[7]);
        for &v in vr {
            sum += v * v;
        }
        let gain = sqrt_len / sum.sqrt().max(1e-12);
        for ((d, &v), &g) in dst.iter_mut().zip(src).zip(gamma) {
            *d = v * gain * g;
        }
    }
}

/// `e^x` for numbers up to 80, right to a few parts in ten million.
#[inline]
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

/// Softmax over a row that is already scaled by `1 / sqrt(HEAD)`, using `rten-vecmath` runtime SIMD.
#[inline]
fn softmax_unit(scores: &mut [f32]) {
    Softmax::new_mut(scores).dispatch();
}

/// GELU over chunks, optionally parallelized across threads.
fn bend(values: &mut [f32], threads: usize) {
    if threads <= 1 || values.len() < 65_536 {
        bend_slice(values);
        return;
    }
    let chunk = values.len().div_ceil(threads).next_multiple_of(WIDE);
    rayon::in_place_scope(|scope| {
        for part in values.chunks_mut(chunk) {
            scope.spawn(move |_| bend_slice(part));
        }
    });
}

/// Exact GELU `0.5 * x * (1 + erf(x / sqrt(2)))` using `rten-vecmath::Erf` runtime SIMD.
#[inline]
fn bend_slice(values: &mut [f32]) {
    let mut tmp = vec![0.0f32; values.len().min(4096)];
    let erf = Erf {};
    for chunk in values.chunks_mut(4096) {
        let buf = &mut tmp[..chunk.len()];
        for (d, &v) in buf.iter_mut().zip(chunk.iter()) {
            *d = v * core::f32::consts::FRAC_1_SQRT_2;
        }
        erf.map_mut(buf);
        for (v, &e) in chunk.iter_mut().zip(buf.iter()) {
            *v = 0.5 * *v * (1.0 + e);
        }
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
        bend(&mut values, 1);
        for (v, want) in values.iter().zip([-0.004_049_7, -0.158_655_25, 0.0, 0.345_731_23, 0.841_344_8, 2.995_950_3]) { assert!((v - want).abs() < 1e-6, "{v} and {want}"); }
    }
}
