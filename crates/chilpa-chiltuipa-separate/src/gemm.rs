//! Single unsafe boundary isolating `matrixmultiply::sgemm` calls.
//!
//! Splits row-major matrix multiplications across `std::thread::scope` when large enough.
use core::sync::atomic::{AtomicBool, Ordering};

/// Computes `C = A * B` for row-major matrices `A: [m, k]`, `B: [k, n]`, `C: [m, n]`.
///
/// Panics only if slice dimensions disagree (all callers validate sizes).
#[allow(clippy::too_many_arguments)]
pub(crate) fn matmul_f32(m: usize, k: usize, n: usize, a: &[f32], b: &[f32], c: &mut [f32], threads: usize, cancel: &AtomicBool) {
    if m == 0 || k == 0 || n == 0 || cancel.load(Ordering::Relaxed) {
        return;
    }
    debug_assert_eq!(a.len(), m * k);
    debug_assert_eq!(b.len(), k * n);
    debug_assert_eq!(c.len(), m * n);

    let work = m.saturating_mul(k).saturating_mul(n);
    let nthreads = threads.clamp(1, 8).min(m);
    if nthreads <= 1 || work < 262_144 {
        gemm_chunk(m, k, n, a, b, c);
        return;
    }

    let rows_per = m.div_ceil(nthreads);
    std::thread::scope(|scope| {
        for (a_part, c_part) in a.chunks(rows_per * k).zip(c.chunks_mut(rows_per * n)) {
            let chunk_m = a_part.len() / k;
            scope.spawn(move || {
                if !cancel.load(Ordering::Relaxed) {
                    gemm_chunk(chunk_m, k, n, a_part, b, c_part);
                }
            });
        }
    });
}

#[inline]
fn gemm_chunk(m: usize, k: usize, n: usize, a: &[f32], b: &[f32], c: &mut [f32]) {
    // Bounds verified before entering the unsafe block.
    assert!(a.len() >= m * k && b.len() >= k * n && c.len() >= m * n);
    // Safety: `a`, `b`, `c` are valid contiguous row-major slices with lengths checked above,
    // strides match `[m, k]`, `[k, n]`, `[m, n]`, and `c` does not alias `a` or `b`.
    unsafe {
        matrixmultiply::sgemm(
            m,
            k,
            n,
            1.0,
            a.as_ptr(),
            k as isize,
            1,
            b.as_ptr(),
            n as isize,
            1,
            0.0,
            c.as_mut_ptr(),
            n as isize,
            1,
        );
    }
}
