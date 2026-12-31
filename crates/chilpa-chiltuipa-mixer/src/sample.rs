//! The two kinds of sample. Everything is calculated in f64, which holds every f32 exactly.

pub trait Sample: Copy {
    const SILENCE: Self;
    fn to_f64(self) -> f64;
    fn from_f64(x: f64) -> Self;
}

impl Sample for f32 {
    const SILENCE: f32 = 0.0;
    fn to_f64(self) -> f64 { f64::from(self) }
    fn from_f64(x: f64) -> f32 { x as f32 }
}

impl Sample for f64 {
    const SILENCE: f64 = 0.0;
    fn to_f64(self) -> f64 { self }
    fn from_f64(x: f64) -> f64 { x }
}
