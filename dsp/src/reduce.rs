use crate::{coef, db_to_lin, BLOCK};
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

/// Knocks on the desk, keys and mouse clicks, also in the middle of a word.
///
/// The voice network already splits the sound into "voice" and "the rest". A knock is a sudden jump
/// in the rest, and a known share of it always leaks into the voice. While a knock lasts, that share
/// is worked out from the rest and taken out of the voice, frequency by frequency. Where the voice is
/// stronger than the leak it passes untouched. Adds 5 ms of delay.
pub struct Knock {
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    win: Vec<f32>,
    dry: std::collections::VecDeque<f32>,
    voice_prev: Vec<f32>,
    rest_prev: Vec<f32>,
    overlap: Vec<f32>,
    ta: Vec<f32>,
    tb: Vec<f32>,
    sa: Vec<Complex32>,
    sb: Vec<Complex32>,
    scratch_f: Vec<Complex32>,
    scratch_i: Vec<Complex32>,
    rest_pow: Vec<f32>,
    gain: Vec<f32>,
    slow: [f32; BANDS],
    hold: [u32; BANDS],
    calm: u32,
    last: u32,
    pub hits: u32,
}
const KH: usize = 240;
const KN: usize = KH * 2;
const KB: usize = KN / 2 + 1;
const BANDS: usize = 3;
fn band_of(k: usize) -> usize {
    // 100 Hz per bin: thump, body, click
    if k < 5 { 0 } else if k < 25 { 1 } else { 2 }
}
impl Default for Knock {
    fn default() -> Self {
        let mut p = RealFftPlanner::<f32>::new();
        let fwd = p.plan_fft_forward(KN);
        let inv = p.plan_fft_inverse(KN);
        Knock {
            scratch_f: fwd.make_scratch_vec(),
            scratch_i: inv.make_scratch_vec(),
            fwd,
            inv,
            win: (0..KN).map(|i| (std::f32::consts::PI * (i as f32 + 0.5) / KN as f32).sin()).collect(),
            dry: Default::default(),
            voice_prev: vec![0.0; KH],
            rest_prev: vec![0.0; KH],
            overlap: vec![0.0; KH],
            ta: vec![0.0; KN],
            tb: vec![0.0; KN],
            sa: vec![Complex32::default(); KB],
            sb: vec![Complex32::default(); KB],
            rest_pow: vec![0.0; KB],
            gain: vec![1.0; KB],
            slow: [1e-9; BANDS],
            hold: [0; BANDS],
            calm: 99,
            last: 99,
            hits: 0,
        }
    }
}
impl Knock {
    /// Remember the sound as it was before the network.
    pub fn before(&mut self, x: &[f32]) {
        self.dry.extend(x.iter());
        while self.dry.len() > 48 * 200 {
            self.dry.pop_front();
        }
    }
    /// `delay`: how many samples late the network answers. `leak`: share of a knock it lets through.
    pub fn process(&mut self, amount: f32, delay: usize, leak: f32, x: &mut [f32]) {
        let a = (amount / 100.0).clamp(0.0, 1.0);
        let have = self.dry.len();
        let need = delay + x.len();
        let floor = db_to_lin(-8.0 - 28.0 * a);
        let leak = leak * (0.4 + 0.6 * a);
        for (h, hop) in x.chunks_exact_mut(KH).enumerate() {
            for i in 0..KH {
                let at = h * KH + i;
                let d = if have >= need { self.dry[have - need + at] } else { 0.0 };
                let r = if have >= need { d - hop[i] } else { 0.0 };
                self.ta[i] = self.voice_prev[i] * self.win[i];
                self.ta[i + KH] = hop[i] * self.win[i + KH];
                self.tb[i] = self.rest_prev[i] * self.win[i];
                self.tb[i + KH] = r * self.win[i + KH];
                self.voice_prev[i] = hop[i];
                self.rest_prev[i] = r;
            }
            let _ = self.fwd.process_with_scratch(&mut self.ta, &mut self.sa, &mut self.scratch_f);
            let _ = self.fwd.process_with_scratch(&mut self.tb, &mut self.sb, &mut self.scratch_f);
            let mut e = [1e-9f32; BANDS];
            let mut voice = 0.0f32;
            for k in 0..KB {
                let p = self.sb[k].norm_sqr();
                // a knock rings on: follow it down no faster than about 25 dB in 50 ms
                self.rest_pow[k] = p.max(self.rest_pow[k] * 0.56);
                e[band_of(k)] += p;
                voice += self.sa[k].norm_sqr();
            }
            let mut new = false;
            for b in 0..BANDS {
                let j = e[b] / self.slow[b];
                if j > 4.0 && e[b] > 0.02 {
                    new |= self.hold[b] == 0;
                    self.hold[b] = 16; // 80 ms
                } else {
                    self.hold[b] = self.hold[b].saturating_sub(1);
                }
                let up = coef(400.0, 200.0);
                let down = coef(60.0, 200.0);
                self.slow[b] = e[b] + (self.slow[b] - e[b]) * if e[b] > self.slow[b] { up } else { down };
                self.slow[b] = self.slow[b].max(1e-9);
            }
            self.calm = self.calm.saturating_add(1);
            // for the counter only: small leftovers of ordinary speech are not knocks
            let all: f32 = e.iter().sum();
            if (new || self.calm < 4) && all > 1.0 && all > voice * 0.5 {
                if self.last > 30 {
                    self.hits += 1;
                }
                self.last = 0;
            }
            self.last = self.last.saturating_add(1);
            if new {
                self.calm = 0;
            }
            for k in 0..KB {
                let want = if self.hold[band_of(k)] > 0 && a > 0.0 {
                    let v = self.sa[k].norm_sqr() + 1e-12;
                    let l = leak * leak * self.rest_pow[k];
                    ((v - l).max(0.0) / v).sqrt().max(floor)
                } else {
                    1.0
                };
                self.gain[k] = if want < self.gain[k] { want } else { self.gain[k] + (want - self.gain[k]) * 0.35 };
            }
            for k in 0..KB {
                let g = 0.25 * self.gain[k.saturating_sub(1)] + 0.5 * self.gain[k] + 0.25 * self.gain[(k + 1).min(KB - 1)];
                self.sa[k] *= g;
            }
            self.sa[0].im = 0.0;
            self.sa[KB - 1].im = 0.0;
            let _ = self.inv.process_with_scratch(&mut self.sa, &mut self.ta, &mut self.scratch_i);
            let norm = 1.0 / KN as f32;
            for i in 0..KH {
                hop[i] = self.overlap[i] + self.ta[i] * self.win[i] * norm;
                self.overlap[i] = self.ta[i + KH] * self.win[i + KH] * norm;
            }
        }
    }
}
