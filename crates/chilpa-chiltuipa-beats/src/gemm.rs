//! Safe wrapper around `rten-gemm::GemmExecutor<f32>`.
//!
//! `rten-gemm` dispatches at runtime to AVX-512, AVX2+FMA on x86-64, NEON on aarch64,
//! and a portable fallback elsewhere. Always call inside a scoped `rayon::ThreadPool`
//! so `rayon`'s global thread pool is never initialized.
use crate::{Error, Result};
use rten_gemm::{BiasVector, GemmExecutor, GemmInputA, GemmInputB, GemmOptions, PackedBMatrix};
use rten_tensor::NdTensorView;

pub(crate) struct MatMul {
    exec: GemmExecutor<f32>,
}

impl MatMul {
    pub(crate) fn new() -> Self {
        Self { exec: GemmExecutor::new() }
    }

    pub(crate) fn prepack_b(&self, k: usize, n: usize, b: &[f32]) -> PackedBMatrix<f32> {
        let view = NdTensorView::from_data([k, n], b);
        self.exec.prepack_b(view)
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn matmul_packed_bias(
        &self,
        m: usize,
        k: usize,
        n: usize,
        a: &[f32],
        b: &PackedBMatrix<f32>,
        bias: Option<&[f32]>,
        c: &mut [f32],
    ) -> Result<()> {
        if m == 0 || k == 0 || n == 0 {
            return Ok(());
        }
        let a_view = NdTensorView::from_data([m, k], a);
        let opts = GemmOptions {
            alpha: 1.0,
            beta: 0.0,
            bias: bias.map(BiasVector::Row),
            a_quant: None,
            b_quant: None,
        };
        self.exec.gemm(c, GemmInputA::Unpacked(a_view), GemmInputB::Packed(b), opts).map_err(|_| Error::Multiply)?;
        Ok(())
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sgemm_alpha(
        &self,
        m: usize,
        k: usize,
        n: usize,
        alpha: f32,
        a: &[f32],
        b: &[f32],
        c: &mut [f32],
    ) -> Result<()> {
        if m == 0 || k == 0 || n == 0 {
            return Ok(());
        }
        let a_view = NdTensorView::from_data([m, k], a);
        let b_view = NdTensorView::from_data([k, n], b);
        let opts = GemmOptions {
            alpha,
            beta: 0.0,
            bias: None,
            a_quant: None,
            b_quant: None,
        };
        // Avoid rten-gemm's unpacked-B `gemv` path for `m == 1`, which splits columns into
        // `max(ceil(n / threads), 128)` instead of multiples of `nr`, making rounding depend
        // on the thread count.
        let packed;
        let b_in = if m == 1 {
            packed = self.exec.prepack_b(b_view);
            GemmInputB::Packed(&packed)
        } else {
            GemmInputB::Unpacked(b_view)
        };
        self.exec.gemm(c, GemmInputA::Unpacked(a_view), b_in, opts).map_err(|_| Error::Multiply)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_row_sgemm_is_bit_for_bit_identical_across_threads() {
        let matmul = MatMul::new();
        for (k, n) in [(32usize, 513usize), (513, 32), (32, 1500), (1500, 32)] {
            let a: Vec<f32> = (0..k).map(|i| ((i * 17 + 3) % 97) as f32 * 0.03 - 1.4).collect();
            let b: Vec<f32> = (0..k * n).map(|i| ((i * 31 + 7) % 101) as f32 * 0.02 - 1.0).collect();
            let run = |threads: usize| -> Vec<u32> {
                let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
                let mut c = vec![0.0f32; n];
                pool.install(|| matmul.sgemm_alpha(1, k, n, 0.176_776_7, &a, &b, &mut c)).unwrap();
                c.into_iter().map(f32::to_bits).collect()
            };
            let one = run(1);
            for threads in [2, 3, 4] {
                assert_eq!(run(threads), one, "m=1 k={k} n={n} threads={threads}");
            }
        }
    }
}
