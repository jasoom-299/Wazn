use realfft::RealFftPlanner;
/// 48 logarithmic bars from 60 Hz to 16 kHz, 0..1 for -80..-10 dB.
pub fn bars(x: &[f32]) -> Vec<f32> {
    let n = x.len();
    let mut p = RealFftPlanner::<f32>::new();
    let f = p.plan_fft_forward(n);
    let mut t: Vec<f32> = x.iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos())).collect();
    let mut s = f.make_output_vec();
    let _ = f.process(&mut t, &mut s);
    let hz = 48_000.0 / n as f32;
    (0..48)
        .map(|b| {
            let a = 60.0 * (16_000.0f32 / 60.0).powf(b as f32 / 48.0);
            let c = 60.0 * (16_000.0f32 / 60.0).powf((b + 1) as f32 / 48.0);
            let (i, j) = ((a / hz) as usize, ((c / hz).ceil() as usize).min(s.len() - 1));
            let m = (i..=j.max(i)).map(|k| s[k].norm()).fold(0.0, f32::max) * 4.0 / n as f32;
            let db = 20.0 * m.max(1e-7).log10();
            (((db + 80.0) / 70.0).clamp(0.0, 1.0) * 100.0).round() / 100.0
        })
        .collect()
}
#[cfg(test)]
mod tests {
    #[test]
    fn tone_lands_in_the_right_bar() {
        let x: Vec<f32> = (0..2048).map(|i| 0.3 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48000.0).sin()).collect();
        let b = super::bars(&x);
        let top = b.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap().0;
        let f = 60.0 * (16000.0f32 / 60.0).powf((top as f32 + 0.5) / 48.0);
        assert!((f - 1000.0).abs() < 130.0, "{f}");
    }
}
