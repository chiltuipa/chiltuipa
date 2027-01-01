//! Safe wrapper around `rten-gemm::GemmExecutor<f32>`.
//!
//! `rten-gemm` dispatches at runtime to AVX-512, AVX2+FMA on x86-64, NEON on aarch64,
//! and a portable fallback elsewhere. Always call inside a scoped `rayon::ThreadPool`
//! so `rayon`'s global thread pool is never initialized.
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
    ) {
        if m == 0 || k == 0 || n == 0 {
            return;
        }
        let a_view = NdTensorView::from_data([m, k], a);
        let opts = GemmOptions {
            alpha: 1.0,
            beta: 0.0,
            bias: bias.map(BiasVector::Row),
            a_quant: None,
            b_quant: None,
        };
        let res = self.exec.gemm(c, GemmInputA::Unpacked(a_view), GemmInputB::Packed(b), opts);
        debug_assert!(res.is_ok(), "rten-gemm failed: {res:?}");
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
    ) {
        if m == 0 || k == 0 || n == 0 {
            return;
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
        let res = self.exec.gemm(c, GemmInputA::Unpacked(a_view), GemmInputB::Unpacked(b_view), opts);
        debug_assert!(res.is_ok(), "rten-gemm failed: {res:?}");
    }
}
