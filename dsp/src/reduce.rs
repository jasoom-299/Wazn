use crate::dynamics::Delay;
use crate::{coef, db_to_lin, BLOCK, SR};
use realfft::{num_complex::Complex32, ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

const N: usize = BLOCK * 2;
const BINS: usize = N / 2 + 1;
const SUBWIN: usize = 25;
const NSUB: usize = 6;

/// Steady noise (air conditioner, fans, hiss): learns the noise spectrum and subtracts it.
/// Adds 10 ms of delay.
pub struct Background {
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    win: Vec<f32>,
    prev_in: Vec<f32>,
    overlap: Vec<f32>,
    time: Vec<f32>,
    spec: Vec<Complex32>,
    scratch_f: Vec<Complex32>,
    scratch_i: Vec<Complex32>,
    power: Vec<f32>,
    minima: Vec<[f32; NSUB]>,
    cur_min: Vec<f32>,
    noise: Vec<f32>,
    snr_prev: Vec<f32>,
    gain: Vec<f32>,
    frames: usize,
    sub: usize,
    warm: bool,
    /// blocks since the start: the first averages are too rough to learn from
    age: u32,
    speech: f32,
    rest: f32,
}
impl Default for Background {
    fn default() -> Self {
        let mut p = RealFftPlanner::<f32>::new();
        let fwd = p.plan_fft_forward(N);
        let inv = p.plan_fft_inverse(N);
        let win = (0..N).map(|i| (std::f32::consts::PI * (i as f32 + 0.5) / N as f32).sin()).collect();
        Background {
            scratch_f: fwd.make_scratch_vec(),
            scratch_i: inv.make_scratch_vec(),
            fwd,
            inv,
            win,
            prev_in: vec![0.0; BLOCK],
            overlap: vec![0.0; BLOCK],
            time: vec![0.0; N],
            spec: vec![Complex32::default(); BINS],
            power: vec![0.0; BINS],
            minima: vec![[f32::MAX; NSUB]; BINS],
            cur_min: vec![f32::MAX; BINS],
            noise: vec![0.0; BINS],
            snr_prev: vec![1.0; BINS],
            gain: vec![1.0; BINS],
            frames: 0,
            sub: 0,
            warm: false,
            age: 0,
            speech: 0.0,
            rest: 1.0,
        }
    }
}
impl Background {
    pub fn process(&mut self, amount: f32, x: &mut [f32]) {
        debug_assert_eq!(x.len(), BLOCK);
        for i in 0..BLOCK {
            self.time[i] = self.prev_in[i] * self.win[i];
            self.time[i + BLOCK] = x[i] * self.win[i + BLOCK];
        }
        self.prev_in.copy_from_slice(x);
        let _ = self.fwd.process_with_scratch(&mut self.time, &mut self.spec, &mut self.scratch_f);

        let a = (amount / 100.0).clamp(0.0, 1.0);
        let floor = db_to_lin(-6.0 - 26.0 * a);
        let over = 1.0 + 0.7 * a;
        self.frames += 1;
        self.age = self.age.saturating_add(1);
        let mut present = 0usize;
        let roll = self.frames >= SUBWIN;
        for k in 0..BINS {
            let p = self.spec[k].norm_sqr() + 1e-12;
            self.power[k] = if self.warm { 0.75 * self.power[k] + 0.25 * p } else { p };
            if self.age > 10 {
                self.cur_min[k] = self.cur_min[k].min(self.power[k]);
            }
            if roll {
                self.minima[k][self.sub] = self.cur_min[k];
                self.cur_min[k] = f32::MAX;
            }
            let m = self.minima[k].iter().fold(self.cur_min[k], |a, b| a.min(*b));
            // the minimum sits below the mean of the noise; 2.2 brings it back
            let est = if m == f32::MAX { p } else { m * 2.2 };
            self.noise[k] = if self.warm { 0.9 * self.noise[k] + 0.1 * est } else { est };
            let post = p / (self.noise[k] * over + 1e-12);
            if (6..200).contains(&k) && self.power[k] > 5.0 * self.noise[k] {
                present += 1;
            }
            let prio = 0.96 * self.snr_prev[k] + 0.04 * (post - 1.0).max(0.0);
            let g = (prio / (1.0 + prio)).max(floor);
            self.snr_prev[k] = g * g * post;
            self.gain[k] = g;
        }
        self.warm = true;
        if roll {
            self.frames = 0;
            self.sub = (self.sub + 1) % NSUB;
        }
        // bins that clearly stand out of the noise mean somebody is talking; otherwise go lower still
        self.speech = if present >= 7 { 1.0 } else { (self.speech - 0.06).max(0.0) };
        let quiet = if self.speech > 0.0 { 1.0 } else { db_to_lin(-14.0 * a) };
        self.rest += (quiet - self.rest) * if quiet > self.rest { 0.7 } else { 0.15 };
        // smooth across frequency: less "musical" noise
        for k in 0..BINS {
            let lo = k.saturating_sub(1);
            let hi = (k + 1).min(BINS - 1);
            let g = if amount <= 0.0 { 1.0 } else { 0.25 * self.gain[lo] + 0.5 * self.gain[k] + 0.25 * self.gain[hi] } * self.rest;
            self.spec[k] *= g;
        }
        self.spec[0].im = 0.0;
        self.spec[BINS - 1].im = 0.0;
        let _ = self.inv.process_with_scratch(&mut self.spec, &mut self.time, &mut self.scratch_i);
        let norm = 1.0 / N as f32;
        for i in 0..BLOCK {
            x[i] = self.overlap[i] + self.time[i] * self.win[i] * norm;
            self.overlap[i] = self.time[i + BLOCK] * self.win[i + BLOCK] * norm;
        }
    }
}

/// Short knocks (keyboard, mouse, desk bumps): finds sudden bursts and ducks them for a moment.
/// Adds 5 ms of delay.
pub struct Impact {
    delay: Delay,
    lp: f32,
    lp_d: f32,
    fast: f32,
    slow: f32,
    lowfast: f32,
    lowslow: f32,
    hold: usize,
    g: f32,
    pub hits: u32,
}
impl Default for Impact {
    fn default() -> Self {
        Impact { delay: Delay::new(240), lp: 0.0, lp_d: 0.0, fast: 0.0, slow: 0.0, lowfast: 0.0, lowslow: 0.0, hold: 0, g: 1.0, hits: 0 }
    }
}
impl Impact {
    /// `voice`: how sure we are that someone is speaking right now, 0..1.
    pub fn process(&mut self, amount: f32, voice: f32, x: &mut [f32]) {
        let fs = SR as f32;
        let a = (amount / 100.0).clamp(0.0, 1.0);
        let thr = 14.0 - 6.0 * a; // dB jump that counts as a knock
        let ratio = 10f32.powf(thr / 10.0);
        let voice = voice.clamp(0.0, 1.0);
        // while someone is speaking stay gentle, otherwise t and k sounds would suffer
        let depth = db_to_lin(-(8.0 + 26.0 * a) * (1.0 - 0.75 * voice));
        let xo = 1.0 - coef(1000.0 / (2.0 * std::f32::consts::PI * 1300.0), fs);
        let fa = coef(0.25, fs);
        let fr = coef(6.0, fs);
        let sa = coef(35.0, fs);
        let sr = coef(180.0, fs);
        let ga = coef(0.6, fs);
        let gr = coef(22.0, fs);
        let hold = (0.028 * fs) as usize;
        for v in x.iter_mut() {
            let inp = *v;
            self.lp += (inp - self.lp) * xo;
            let hi = inp - self.lp;
            let ph = hi * hi;
            let pl = self.lp * self.lp;
            self.fast = ph + (self.fast - ph) * if ph > self.fast { fa } else { fr };
            self.lowfast = pl + (self.lowfast - pl) * if pl > self.lowfast { fa } else { fr };
            let is_hit = (self.fast > self.slow * ratio && self.fast > 2.5e-6) || (self.lowfast > self.lowslow * ratio * 2.5 && self.lowfast > 4e-5 && voice < 0.4);
            self.slow = ph + (self.slow - ph) * if ph > self.slow { sa } else { sr };
            self.lowslow = pl + (self.lowslow - pl) * if pl > self.lowslow { sa } else { sr };
            if is_hit && a > 0.0 {
                if self.hold == 0 {
                    self.hits += 1;
                }
                self.hold = hold;
            }
            let target = if self.hold > 0 {
                self.hold -= 1;
                depth
            } else {
                1.0
            };
            self.g = target + (self.g - target) * if target < self.g { ga } else { gr };
            let d = self.delay.step(inp);
            self.lp_d += (d - self.lp_d) * xo;
            let dh = d - self.lp_d;
            // the low part of a knock is ducked too, but less when there is a voice under it
            let gl = self.g + (1.0 - self.g) * voice;
            *v = self.lp_d * gl + dh * self.g;
        }
    }
}
