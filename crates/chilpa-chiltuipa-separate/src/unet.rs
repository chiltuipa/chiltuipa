//! Spleeter 2-stems U-Net forward pass using tiled `im2col`/`col2im` and bounded scratch buffers.
//!
//! Layout throughout is NHWC (`[height, width, channels]`), matching TensorFlow and avoiding transposes.
use crate::format::{DecLayer, EncLayer, StemWeights, CHUNK_FRAMES, FREQ_BINS};
use crate::gemm::matmul_f32;
use crate::{Cancel, Error, Result};

const LEAKY_ALPHA: f32 = 0.2;
/// Target maximum number of elements in the reusable `im2col`/`col2im` scratch buffer (~4 MiB).
const TILE_ELEMS: usize = 1_048_576;

pub(crate) struct Workspace {
    kernel_buf: Vec<f32>,
    col_buf: Vec<f32>,
    gemm_out: Vec<f32>,
}

impl Workspace {
    pub(crate) fn new(max_kernel_elems: usize) -> Self {
        Self {
            kernel_buf: Vec::with_capacity(max_kernel_elems),
            col_buf: Vec::new(),
            gemm_out: Vec::new(),
        }
    }
}

/// Runs one U-Net stem on `input` (`[CHUNK_FRAMES, FREQ_BINS, 2]`) and writes a sigmoid mask
/// of the same shape into `out`.
pub(crate) fn run_stem(
    stem: &StemWeights,
    input: &[f32],
    out: &mut [f32],
    ws: &mut Workspace,
    threads: usize,
    cancel: &Cancel,
) -> Result<()> {
    let mut h = CHUNK_FRAMES;
    let mut w = FREQ_BINS;
    let mut cur = input.to_vec();
    let mut skips: Vec<(usize, usize, Vec<f32>)> = Vec::with_capacity(5);

    // Encoder: 6 Conv2D(5x5, stride=2, SAME) layers.
    for (i, layer) in stem.enc.iter().enumerate() {
        check_cancel(cancel)?;
        let out_h = h / 2;
        let out_w = w / 2;
        let mut skip = vec![0.0f32; out_h * out_w * layer.out_c];
        conv2d_5x5_s2(layer, &cur, h, w, &mut skip, ws, threads, cancel)?;
        check_cancel(cancel)?;
        if let Some((ref scale, ref shift)) = layer.bn {
            // Skip connection keeps pre-BN `conv+bias`; next layer receives `LeakyReLU(BN(skip))`.
            let mut next = vec![0.0f32; skip.len()];
            apply_bn_leaky(&skip, &mut next, scale, shift);
            skips.push((out_h, out_w, skip));
            cur = next;
        } else {
            // Bottleneck feeds `conv5/BiasAdd` directly to the first decoder layer.
            cur = skip;
        }
        h = out_h;
        w = out_w;
        let _ = i;
    }

    // Decoder: 6 Conv2DTranspose(5x5, stride=2, SAME) layers.
    for (j, layer) in stem.dec.iter().enumerate() {
        check_cancel(cancel)?;
        let out_h = h * 2;
        let out_w = w * 2;
        let mut up = vec![0.0f32; out_h * out_w * layer.out_c];
        deconv2d_5x5_s2(layer, &cur, h, w, &mut up, ws, threads, cancel)?;
        check_cancel(cancel)?;
        apply_relu_bn(&mut up, &layer.bias, &layer.bn_scale, &layer.bn_shift);
        h = out_h;
        w = out_w;
        if j < 5 {
            let (sh, sw, skip) = skips.pop().ok_or(Error::BrokenModel)?;
            if sh != h || sw != w {
                return Err(Error::BrokenModel);
            }
            cur = concat_channels(&skip, &up, h * w, layer.out_c, layer.out_c);
        } else {
            cur = up;
        }
    }

    check_cancel(cancel)?;
    conv2d_out_dilated(&stem.out_kernel, stem.out_bias, &cur, h, w, out);
    Ok(())
}

fn check_cancel(cancel: &Cancel) -> Result<()> {
    if cancel.is_cancelled() { Err(Error::Cancelled) } else { Ok(()) }
}

/// Conv2D with `5x5` kernel, stride `2`, TF `SAME` padding (`pad_top = pad_left = 1`).
#[allow(clippy::too_many_arguments)]
fn conv2d_5x5_s2(
    layer: &EncLayer,
    input: &[f32],
    in_h: usize,
    in_w: usize,
    out: &mut [f32],
    ws: &mut Workspace,
    threads: usize,
    cancel: &Cancel,
) -> Result<()> {
    let out_h = in_h / 2;
    let out_w = in_w / 2;
    let in_c = layer.in_c;
    let out_c = layer.out_c;
    let k = 25 * in_c;
    let rows_per_tile = (TILE_ELEMS / (out_w * k).max(1)).clamp(1, out_h);

    let kernel = layer.kernel.unpack_into(&mut ws.kernel_buf);
    ws.col_buf.resize(rows_per_tile * out_w * k, 0.0);
    ws.gemm_out.resize(rows_per_tile * out_w * out_c, 0.0);

    for oh_start in (0..out_h).step_by(rows_per_tile) {
        check_cancel(cancel)?;
        let oh_cnt = rows_per_tile.min(out_h - oh_start);
        let m = oh_cnt * out_w;
        let col = &mut ws.col_buf[..m * k];
        col.fill(0.0);
        for tr in 0..oh_cnt {
            let oh = oh_start + tr;
            for ow in 0..out_w {
                let row_off = (tr * out_w + ow) * k;
                for kh in 0..5 {
                    let ih = (oh * 2 + kh) as isize - 1;
                    if ih < 0 || ih >= in_h as isize {
                        continue;
                    }
                    let ih = ih as usize;
                    for kw in 0..5 {
                        let iw = (ow * 2 + kw) as isize - 1;
                        if iw < 0 || iw >= in_w as isize {
                            continue;
                        }
                        let iw = iw as usize;
                        let src = (ih * in_w + iw) * in_c;
                        let dst = row_off + (kh * 5 + kw) * in_c;
                        col[dst..dst + in_c].copy_from_slice(&input[src..src + in_c]);
                    }
                }
            }
        }
        let dst_gemm = &mut ws.gemm_out[..m * out_c];
        matmul_f32(m, k, out_c, col, kernel, dst_gemm, threads, cancel.flag());
        let out_slice = &mut out[oh_start * out_w * out_c..(oh_start + oh_cnt) * out_w * out_c];
        for (pixel, g) in out_slice.chunks_exact_mut(out_c).zip(dst_gemm.chunks_exact(out_c)) {
            for ((o, &v), &b) in pixel.iter_mut().zip(g).zip(&layer.bias) {
                *o = v + b;
            }
        }
    }
    Ok(())
}

/// Conv2DTranspose with `5x5` kernel, stride `2`, TF `SAME` padding (`pad_top = pad_left = 1`).
#[allow(clippy::too_many_arguments)]
fn deconv2d_5x5_s2(
    layer: &DecLayer,
    input: &[f32],
    in_h: usize,
    in_w: usize,
    out: &mut [f32],
    ws: &mut Workspace,
    threads: usize,
    cancel: &Cancel,
) -> Result<()> {
    let out_h = in_h * 2;
    let out_w = in_w * 2;
    let in_c = layer.in_c;
    let out_c = layer.out_c;
    let n = 25 * out_c;
    let rows_per_tile = (TILE_ELEMS / (in_w * n).max(1)).clamp(1, in_h);

    let kernel = layer.kernel.unpack_into(&mut ws.kernel_buf);
    ws.gemm_out.resize(rows_per_tile * in_w * n, 0.0);

    for ih_start in (0..in_h).step_by(rows_per_tile) {
        check_cancel(cancel)?;
        let ih_cnt = rows_per_tile.min(in_h - ih_start);
        let m = ih_cnt * in_w;
        let a = &input[ih_start * in_w * in_c..(ih_start + ih_cnt) * in_w * in_c];
        let g = &mut ws.gemm_out[..m * n];
        matmul_f32(m, in_c, n, a, kernel, g, threads, cancel.flag());
        for tr in 0..ih_cnt {
            let ih = ih_start + tr;
            for iw in 0..in_w {
                let row = &g[(tr * in_w + iw) * n..(tr * in_w + iw + 1) * n];
                for kh in 0..5 {
                    let oh = (ih * 2 + kh) as isize - 1;
                    if oh < 0 || oh >= out_h as isize {
                        continue;
                    }
                    let oh = oh as usize;
                    for kw in 0..5 {
                        let ow = (iw * 2 + kw) as isize - 1;
                        if ow < 0 || ow >= out_w as isize {
                            continue;
                        }
                        let ow = ow as usize;
                        let src = (kh * 5 + kw) * out_c;
                        let dst = (oh * out_w + ow) * out_c;
                        for c in 0..out_c {
                            out[dst + c] += row[src + c];
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Final `4x4` dilated-2 convolution (`1 -> 2`) with padding `3` on all sides, followed by sigmoid.
fn conv2d_out_dilated(kernel: &[f32], bias: [f32; 2], input: &[f32], h: usize, w: usize, out: &mut [f32]) {
    let hi = h as isize;
    let wi = w as isize;
    for oh in 0..h {
        let base_h = oh as isize - 3;
        for ow in 0..w {
            let base_w = ow as isize - 3;
            let mut s0 = bias[0];
            let mut s1 = bias[1];
            for kh in 0..4 {
                let ih = base_h + (kh as isize) * 2;
                if ih < 0 || ih >= hi {
                    continue;
                }
                let row = ih as usize * w;
                for kw in 0..4 {
                    let iw = base_w + (kw as isize) * 2;
                    if iw < 0 || iw >= wi {
                        continue;
                    }
                    let v = input[row + iw as usize];
                    let k = (kh * 4 + kw) * 2;
                    s0 += v * kernel[k];
                    s1 += v * kernel[k + 1];
                }
            }
            let idx = (oh * w + ow) * 2;
            out[idx] = 1.0 / (1.0 + (-s0).exp());
            out[idx + 1] = 1.0 / (1.0 + (-s1).exp());
        }
    }
}

fn apply_bn_leaky(src: &[f32], dst: &mut [f32], scale: &[f32], shift: &[f32]) {
    let c = scale.len();
    for (sp, dp) in src.chunks_exact(c).zip(dst.chunks_exact_mut(c)) {
        for (((d, &v), &s), &b) in dp.iter_mut().zip(sp).zip(scale).zip(shift) {
            let x = v * s + b;
            *d = if x >= 0.0 { x } else { x * LEAKY_ALPHA };
        }
    }
}

fn apply_relu_bn(data: &mut [f32], bias: &[f32], scale: &[f32], shift: &[f32]) {
    let c = scale.len();
    for pixel in data.chunks_exact_mut(c) {
        for (((v, &b), &s), &sh) in pixel.iter_mut().zip(bias).zip(scale).zip(shift) {
            let r = (*v + b).max(0.0);
            *v = r * s + sh;
        }
    }
}

fn concat_channels(skip: &[f32], up: &[f32], pixels: usize, c_skip: usize, c_up: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; pixels * (c_skip + c_up)];
    for ((dst, s), u) in out.chunks_exact_mut(c_skip + c_up).zip(skip.chunks_exact(c_skip)).zip(up.chunks_exact(c_up)) {
        dst[..c_skip].copy_from_slice(s);
        dst[c_skip..].copy_from_slice(u);
    }
    out
}
