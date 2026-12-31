//! Small sums the other parts share.

/// 0 at `from` and below, 1 at `to` and above, a straight line between them.
pub fn ramp(x: f64, from: f64, to: f64) -> f64 { ((x - from) / (to - from)).clamp(0.0, 1.0) }

pub fn mean(v: &[f64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

/// The standard deviation.
pub fn spread(v: &[f64]) -> f64 {
    let m = mean(v);
    (v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / v.len().max(1) as f64).sqrt()
}

pub fn largest(v: &[f64]) -> f64 { v.iter().copied().fold(0.0, f64::max) }

/// The first of the largest values, and its place.
pub fn peak(v: impl IntoIterator<Item = f64>) -> Option<(usize, f64)> {
    let mut best: Option<(usize, f64)> = None;
    for (i, x) in v.into_iter().enumerate() {
        if best.is_none_or(|(_, b)| x > b) { best = Some((i, x)); }
    }
    best
}

/// 0 for two lists of the same shape, 1 for two that share nothing.
pub fn unlike(a: &[f64], b: &[f64]) -> f64 {
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let size = (dot(a, a) * dot(b, b)).sqrt();
    if size > 1e-12 { 1.0 - dot(a, b) / size } else { 0.0 }
}

/// The mean of some rows, column by column.
pub fn mean_row<const N: usize>(rows: &[[f64; N]]) -> [f64; N] {
    let mut sum = [0.0; N];
    for row in rows {
        for (s, x) in sum.iter_mut().zip(row) { *s += x; }
    }
    sum.map(|s| s / rows.len().max(1) as f64)
}
