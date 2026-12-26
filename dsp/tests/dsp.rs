use wazn_dsp::cfg::*;
use wazn_dsp::chain::*;
use wazn_dsp::*;

const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../vendor/DeepFilterNet/assets/");

fn wav(name: &str) -> Vec<f32> {
    let mut r = hound::WavReader::open(format!("{ASSETS}{name}")).unwrap();
    let s = r.spec();
    assert_eq!(s.sample_rate, 48000);
    let v: Vec<f32> = match s.sample_format {
        hound::SampleFormat::Int => r.samples::<i32>().map(|x| x.unwrap() as f32 / (1i64 << (s.bits_per_sample - 1)) as f32).collect(),
        _ => r.samples::<f32>().map(|x| x.unwrap()).collect(),
    };
    v.chunks(s.channels as usize).map(|c| c[0]).collect()
}
fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as f32 / u32::MAX as f32 * 2.0 - 1.0
        })
        .collect()
}
fn run<F: FnMut(&mut [f32])>(x: &[f32], mut f: F) -> Vec<f32> {
    let mut y = x.to_vec();
    for b in y.chunks_exact_mut(BLOCK) {
        f(b);
    }
    y
}
/// scale-invariant SNR after finding the best delay
fn sisdr(clean: &[f32], est: &[f32]) -> (f32, usize) {
    let n = clean.len().min(est.len()) - 4800;
    let mut best = (f32::MIN, 0);
    for d in (0..2400).step_by(1) {
        let (mut ab, mut bb) = (0f64, 0f64);
        let mut i = 0;
        while i < n {
            ab += clean[i] as f64 * est[i + d] as f64;
            bb += clean[i] as f64 * clean[i] as f64;
            i += 7;
        }
        let a = ab / bb;
        let (mut e, mut s) = (0f64, 0f64);
        let mut i = 0;
        while i < n {
            let t = a * clean[i] as f64;
            s += t * t;
            e += (est[i + d] as f64 - t).powi(2);
            i += 7;
        }
        let v = (10.0 * (s / e).log10()) as f32;
        if v > best.0 {
            best = (v, d);
        }
    }
    best
}
fn db(x: f32) -> f32 {
    lin_to_db(x)
}

#[test]
fn eq_matches_its_drawn_curve() {
    let mut bands = flat_bands();
    bands[2].gain = 6.0;
    bands[6].gain = -9.0;
    bands[9].gain = 4.0;
    bands[0] = Band { kind: "highpass".into(), freq: 80.0, gain: 0.0, q: 0.7, on: true };
    let mut worst = 0.0f32;
    for f in [40.0f32, 125.0, 300.0, 1000.0, 2000.0, 5000.0, 12000.0] {
        let mut e = eq::Eq::new();
        e.set(true, 0.0, &bands);
        let x: Vec<f32> = (0..48000).map(|i| 0.1 * (2.0 * std::f32::consts::PI * f * i as f32 / 48000.0).sin()).collect();
        let y = run(&x, |b| e.process(&mut [b]));
        let got = db(rms(&y[24000..]) / rms(&x[24000..]));
        let want: f32 = bands.iter().map(|b| eq::Coefs::design(&b.kind, b.freq, b.gain, b.q).mag_db(f)).sum();
        worst = worst.max((got - want).abs());
    }
    println!("EQ worst error {worst:.3} dB");
    assert!(worst < 0.1);
}

#[test]
fn gate_closes_on_room_noise_and_opens_for_voice() {
    let clean = wav("clean_freesound_33711.wav");
    let nz = noise(clean.len() + 48000 * 4, 5);
    let mut x: Vec<f32> = nz.iter().map(|v| v * 0.004).collect();
    for (i, v) in clean.iter().enumerate() {
        x[i + 48000 * 4] += v;
    }
    let c = GateCfg { on: true, auto: true, ..Default::default() };
    let mut g = dynamics::Gate::default();
    let y = run(&x, |b| g.process(&c, b));
    let q = db(rms(&y[96000..180000])) - db(rms(&x[96000..180000]));
    let v = db(rms(&y[48000 * 4..])) - db(rms(&x[48000 * 4..]));
    println!("gate: noise {q:.1} dB, voice {v:.2} dB, threshold {:.1}", g.threshold_now);
    assert!(q < -35.0 && v > -0.6);
}

#[test]
fn compressor_evens_out_and_limiter_never_passes_ceiling() {
    let clean = wav("clean_freesound_33711.wav");
    let mut x = clean.clone();
    for (i, v) in x.iter_mut().enumerate() {
        *v *= if (i / 48000) % 2 == 0 { 1.0 } else { 0.25 };
    }
    let c = CompCfg { on: true, amount: 80.0, ..Default::default() };
    let mut k = dynamics::Compressor::default();
    let y = run(&x, |b| k.process(&c, b));
    let speech = |v: &[f32], odd: usize| {
        let mut l: Vec<f32> = v.chunks(48000).enumerate().filter(|(i, _)| i % 2 == odd).flat_map(|(_, s)| s.chunks(2400).map(rms)).collect();
        l.sort_by(|a, b| b.partial_cmp(a).unwrap());
        db(rms(&l[..l.len() / 4]))
    };
    let (b0, a0) = (speech(&x, 0) - speech(&x, 1), speech(&y, 0) - speech(&y, 1));
    println!("loud/quiet seconds differ by {b0:.1} dB before, {a0:.1} dB after");
    assert!(a0 < b0 - 3.0);
    let mut l = dynamics::Limiter::new(-1.0);
    let hot: Vec<f32> = y.iter().map(|v| v * 8.0).collect();
    let z = run(&hot, |b| l.process(&mut [b]));
    println!("limiter: in {:.1} dBFS, out {:.2} dBFS", db(peak(&hot)), db(peak(&z)));
    assert!(peak(&z) <= db_to_lin(-1.0) + 1e-6);
}

fn ai(mode: &str) -> f32 {
    let clean = wav("clean_freesound_33711.wav");
    let noisy = wav("noisy_snr0.wav");
    let before = sisdr(&clean, &noisy).0;
    let c = AiCfg { on: true, mode: mode.into(), strength: 100.0 };
    let mut n = wazn_dsp::ai::Isolator::default();
    let t0 = std::time::Instant::now();
    let mut warm = vec![0.0; BLOCK];
    n.process(&c, &mut warm);
    while n.loading() {
        std::thread::sleep(std::time::Duration::from_millis(5));
        n.process(&c, &mut warm);
    }
    let init = t0.elapsed();
    let t = std::time::Instant::now();
    let y = run(&noisy, |b| {
        n.process(&c, b);
    });
    let rt = t.elapsed().as_secs_f32() / (noisy.len() as f32 / 48000.0);
    let (after, d) = sisdr(&clean, &y);
    println!("AI {mode}: SNR {before:.1} -> {after:.1} dB, delay {:.0} ms, start {:?}, CPU {:.2}% of one core", d as f32 / 48.0, init, rt * 100.0);
    after - before
}
#[test]
fn ai_light() {
    assert!(ai("light") > 5.0);
}
#[test]
fn ai_ultra() {
    assert!(ai("ultra") > 8.0);
}

#[test]
fn steady_background_goes_down_voice_stays() {
    let clean = wav("clean_freesound_33711.wav");
    let nz = noise(clean.len(), 9);
    let mut lp = 0.0;
    let ac: Vec<f32> = nz.iter().map(|v| { lp += (v - lp) * 0.08; lp * 0.05 + v * 0.002 }).collect();
    let mut sig: Vec<f32> = ac[..48000 * 2].to_vec();
    sig.extend(clean.iter().zip(&ac).map(|(a, b)| a + b));
    let mut b = reduce::Background::default();
    let y = run(&sig, |x| b.process(80.0, x));
    let drop = db(rms(&y[60000..94000])) - db(rms(&sig[60000..94000]));
    let (s0, _) = sisdr(&clean, &sig[96000..]);
    let (s1, d) = sisdr(&clean, &y[96000..]);
    println!("background: {drop:.1} dB, SNR {s0:.1} -> {s1:.1} dB, delay {d}");
    assert!(drop < -18.0 && s1 > s0 + 2.0);
}

/// A desk knock: a dull thump, the ring of the board and a short click.
fn knock_track(n: usize, every: usize, peak_to: f32) -> Vec<f32> {
    let nz = noise(n, 77);
    let mut x = vec![0.0f32; n];
    let mut at = 7000;
    let mut k = 0;
    while at + 9000 < n {
        let f = [95.0f32, 130.0, 170.0][k % 3];
        for i in 0..8000 {
            let t = i as f32 / 48000.0;
            let w = 2.0 * std::f32::consts::PI * t;
            x[at + i] += (w * f).sin() * (-t * 38.0).exp() + 0.5 * (w * f * 4.3).sin() * (-t * 60.0).exp() + 0.7 * nz[at + i] * (-t * 420.0).exp();
        }
        at += every;
        k += 1;
    }
    let p = peak(&x);
    x.iter().map(|v| v / p * peak_to).collect()
}
#[test]
fn desk_knocks_disappear_even_while_talking() {
    let clean = wav("clean_freesound_33711.wav");
    let clean = &clean[..480_000];
    let knocks = knock_track(clean.len(), 21_000, 0.35);
    let mix: Vec<f32> = clean.iter().zip(&knocks).map(|(a, b)| a + b).collect();
    let go = |mode: &str, impact: f32, x: &[f32]| {
        let mut c = MicCfg::default();
        c.comp.on = false;
        c.ai = AiCfg { on: true, mode: mode.into(), strength: 100.0 };
        c.nr = NrCfg { on: impact > 0.0, background: 0.0, impact };
        let mut m = MicChain::default();
        m.configure(&c);
        for _ in 0..150 {
            m.process(&c, &mut vec![0.0; BLOCK]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut y = x.to_vec();
        y.extend(vec![0.0; 4800]);
        for b in y.chunks_exact_mut(BLOCK) {
            m.process(&c, b);
        }
        (y, m.meters.hits)
    };
    // extra energy that the knocks add to what friends hear, against the energy of the knocks
    let heard = |mode: &str, impact: f32| {
        let (a, hits) = go(mode, impact, &mix);
        let (b, false_hits) = go(mode, impact, clean);
        let (mut more, mut all) = (0.0f32, 0.0f32);
        for i in 0..clean.len() / 960 {
            let r = i * 960..(i + 1) * 960;
            more += (rms(&a[r.clone()]).powi(2) - rms(&b[r.clone()]).powi(2)).max(0.0);
            all += rms(&knocks[r]).powi(2);
        }
        let v = sisdr(clean, &b).0;
        println!("knocks over speech, {mode} impact {impact}: {:.1} dB, voice kept {v:.1} dB, counted {hits} (no knocks: {false_hits})", 10.0 * (more / all).log10());
        (10.0 * (more / all).log10(), v, hits, false_hits)
    };
    let old = heard("light", 0.0);
    let light = heard("light", 80.0);
    let ultra = heard("ultra", 80.0);
    assert!(light.0 < old.0 - 1.0 && ultra.0 < -14.0 && ultra.1 > 30.0);
    assert!(ultra.2 >= 10 && ultra.3 <= 3);
}

#[test]
fn fifo_absorbs_clock_drift_for_an_hour() {
    for ppm in [-300.0f64, 0.0, 300.0] {
        let mut f = fifo::AsyncFifo::new(1, 480);
        let mut acc = 0.0f64;
        let mut ph = 0u64;
        let mut out = vec![0.0; BLOCK];
        let (mut under, mut maxfill) = (0, 0);
        let mut tail = vec![];
        let blocks = 100 * 3600;
        for b in 0..blocks {
            acc += 480.0 * (1.0 + ppm * 1e-6);
            let n = acc as usize;
            acc -= n as f64;
            let x: Vec<f32> = (0..n).map(|i| (2.0 * std::f64::consts::PI * 1000.0 * (((ph + i as u64) % 48000) as f64) / 48000.0).sin() as f32 * 0.5).collect();
            ph += n as u64;
            f.push(&x);
            let ok = f.pull(&mut out);
            if b > 500 {
                if !ok { under += 1; }
                maxfill = maxfill.max(f.fill());
                if b >= blocks - 20 { tail.extend_from_slice(&out); }
            }
        }
        // no jumps: a 0.5 sine at 1 kHz moves at most 0.0654 per sample
        let jump = tail.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        println!("fifo {ppm:+} ppm: underruns {under}, most waiting {:.1} ms, largest step {jump:.4}", maxfill as f32 / 48.0);
        assert!(under == 0 && maxfill < 2400 && jump < 0.067);
    }
}

#[test]
fn fifo_learns_a_device_that_delivers_in_bursts() {
    let mut f = fifo::AsyncFifo::new(1, 480);
    let mut out = vec![0.0; BLOCK];
    let (mut late, mut pending) = (0, 0);
    let rnd = noise(6000, 4);
    for b in 0..6000 {
        pending += 480;
        // three packets at once, at uneven moments
        if b % 3 == 0 && rnd[b] > -0.8 || pending > 1900 {
            f.push(&vec![0.3; pending]);
            pending = 0;
        }
        if !f.pull(&mut out) && b > 1500 { late += 1; }
    }
    println!("bursty device: settled at {:.0} ms, gaps after the first 15 s: {late}", f.delay() as f32 / 48.0);
    assert!(late == 0 && f.delay() < 2900);
}

#[test]
fn full_mic_chain_cost_and_result() {
    let noisy = wav("noisy_snr0.wav");
    for (name, mode) in [("light", "light"), ("ultra", "ultra")] {
        let mut c = MicCfg::default();
        c.ai.mode = mode.into();
        c.nr.on = true;
        c.gate.on = true;
        c.eq.bands[2].gain = 3.0;
        c.eq.bands[7].gain = 2.0;
        let mut m = MicChain::default();
        m.configure(&c);
        let mut w = vec![0.0; BLOCK];
        for _ in 0..200 {
            m.process(&c, &mut w);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let t = std::time::Instant::now();
        let y = run(&noisy, |b| m.process(&c, b));
        let rt = t.elapsed().as_secs_f32() / (noisy.len() as f32 / 48000.0) * 100.0;
        println!("mic chain {name}: {rt:.2}% of one core, out peak {:.2} dBFS", db(peak(&y)));
        assert!(y.iter().all(|v| v.is_finite()) && peak(&y) <= db_to_lin(-0.99));
        let _ = std::fs::create_dir_all("/tmp/out");
        let mut wr = hound::WavWriter::create(format!("/tmp/out/{name}.wav"), hound::WavSpec { channels: 1, sample_rate: 48000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int }).unwrap();
        for v in y { wr.write_sample((v * 32767.0) as i16).unwrap(); }
    }
    let mut f = FxChain::default();
    let mut c = FxCfg { on: true, ..Default::default() };
    c.eq.bands[3].gain = 4.0;
    c.smart.on = true;
    c.spatial.on = true;
    f.configure(&c);
    let (mut l, mut r) = (noisy.clone(), noisy.clone());
    let t = std::time::Instant::now();
    for (a, b) in l.chunks_exact_mut(BLOCK).zip(r.chunks_exact_mut(BLOCK)) { f.process(&c, a, b); }
    println!("channel effects: {:.2}% of one core", t.elapsed().as_secs_f32() / (noisy.len() as f32 / 48000.0) * 100.0);
    assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
}

#[test]
fn replay_keeps_the_last_seconds() {
    let ts = std::path::Path::new("/tmp/replay_src.ts");
    let ok = std::process::Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=60", "-f", "lavfi", "-i", "sine=440:r=48000", "-t", "60", "-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-keyint_min", "60", "-sc_threshold", "0", "-c:a", "aac", "-f", "mpegts"]).arg(ts).status();
    if !matches!(ok, Ok(s) if s.success()) { println!("no ffmpeg, skipped"); return; }
    let data = std::fs::read(ts).unwrap();
    let mut r = replay::ReplayBuffer::new(30.0);
    let per = data.len() as f64 / 60.0;
    let mut i = 0;
    while i < data.len() {
        let e = (i + 7001).min(data.len());
        r.feed(&data[i..e], e as f64 / per);
        i = e;
    }
    for want in [10.0, 30.0] {
        let (got, parts) = r.snapshot(want, 60.0);
        let out: Vec<u8> = parts.iter().flat_map(|p| p.iter().copied()).collect();
        std::fs::write("/tmp/replay_clip.ts", &out).unwrap();
        let s = std::process::Command::new("ffmpeg").args(["-v", "error", "-y", "-i", "/tmp/replay_clip.ts", "-c", "copy", "-movflags", "+faststart", "/tmp/replay_clip.mp4"]).output().unwrap();
        assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stderr));
        let p = std::process::Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", "/tmp/replay_clip.mp4"]).output().unwrap();
        let d: f64 = String::from_utf8_lossy(&p.stdout).trim().parse().unwrap();
        println!("replay: asked {want}s, buffer says {got:.1}s, file is {d:.2}s, held {:.1} MB, errors: {:?}", r.bytes() as f64 / 1e6, String::from_utf8_lossy(&s.stderr));
        assert!((d - want).abs() < 1.6);
    }
    assert!(r.bytes() < (per * 33.0) as usize);
}
