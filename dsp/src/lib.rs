//! Platform-independent audio processing for Wazn. Everything runs at 48 kHz in 10 ms blocks.
pub mod ai;
pub mod cfg;
pub mod chain;
pub mod dynamics;
pub mod eq;
pub mod fifo;
pub mod reduce;
pub mod replay;
pub mod spatial;

pub const SR: usize = 48_000;
/// One processing block: 10 ms.
pub const BLOCK: usize = 480;

#[inline]
pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}
#[inline]
pub fn lin_to_db(x: f32) -> f32 {
    20.0 * x.max(1e-7).log10()
}
pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}
pub fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}
/// One-pole smoothing coefficient for a time constant in milliseconds.
#[inline]
pub fn coef(ms: f32, rate: f32) -> f32 {
    (-1.0 / (ms.max(0.01) * 0.001 * rate)).exp()
}
