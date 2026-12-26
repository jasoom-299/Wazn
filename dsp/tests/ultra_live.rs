use wazn_dsp::cfg::*;
use wazn_dsp::*;
fn wav(n: &str) -> Vec<f32> {
    let mut r = hound::WavReader::open(format!("{}/../vendor/DeepFilterNet/assets/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    r.samples::<i16>().map(|x| x.unwrap() as f32 / 32768.0).collect()
}
fn lag(c: &[f32], e: &[f32]) -> (usize, f32) {
    let mut b = (0, 0.0f32);
    let cc: f32 = c.iter().map(|v| v * v).sum();
    for d in 0..e.len() - c.len() {
        let (mut x, mut ee) = (0.0, 0.0);
        for i in (0..c.len()).step_by(3) { x += c[i] * e[i + d]; ee += e[i + d] * e[i + d]; }
        let r = x * 3.0 / (cc * ee * 3.0 + 1e-9).sqrt();
        if r > b.1 { b = (d, r); }
    }
    b
}
#[test]
fn strong_mode_stays_in_time_after_silence() {
    let (clean, noisy) = (wav("clean_freesound_33711.wav"), wav("noisy_snr0.wav"));
    for lead in [0usize, 100] {
        let mut x = vec![0.0; lead * BLOCK];
        x.extend(&noisy[..48000 * 6]);
        x.extend(vec![0.0; 9600]);
        let c = AiCfg { on: true, mode: "ultra".into(), strength: 100.0 };
        let mut n = ai::Isolator::default();
        let mut w = vec![0.0; BLOCK];
        n.process(&c, &mut w);
        while n.loading() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            n.process(&c, &mut w);
        }
        for b in x.chunks_exact_mut(BLOCK) { n.process(&c, b); }
        let y = &x[lead * BLOCK..];
        let mut seen = vec![];
        for s in [70000usize, 90000, 180000, 200000, 230000] {
            let l = lag(&clean[s..s + 9600], &y[s..s + 9600 + 6000]);
            seen.push(l);
        }
        println!("lead {lead}: {seen:?}");
        assert!(seen.iter().filter(|l| l.1 > 0.8).all(|l| l.0 == seen[0].0));
    }
}
