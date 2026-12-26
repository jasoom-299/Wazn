use std::sync::OnceLock;

const TAPS: usize = 16;
const PHASES: usize = 256;

fn table() -> &'static [[f32; TAPS]] {
    static T: OnceLock<Vec<[f32; TAPS]>> = OnceLock::new();
    T.get_or_init(|| {
        (0..=PHASES)
            .map(|p| {
                let frac = p as f64 / PHASES as f64;
                let mut row = [0f32; TAPS];
                let mut sum = 0.0;
                let mut tmp = [0f64; TAPS];
                for (i, t) in tmp.iter_mut().enumerate() {
                    let x = i as f64 - (TAPS as f64 / 2.0 - 1.0) - frac;
                    let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
                    let u = (x / (TAPS as f64 / 2.0)).clamp(-1.0, 1.0);
                    let win = 0.42 + 0.5 * (std::f64::consts::PI * u).cos() + 0.08 * (2.0 * std::f64::consts::PI * u).cos();
                    *t = sinc * win;
                    sum += *t;
                }
                for i in 0..TAPS {
                    row[i] = (tmp[i] / sum) as f32;
                }
                row
            })
            .collect()
    })
}

/// Joins two devices whose clocks are never exactly equal. Reads a hair faster or slower to keep
/// the wanted amount of audio waiting, so there are no clicks after hours of use.
pub struct AsyncFifo {
    ch: usize,
    buf: Vec<Vec<f32>>,
    pos: f64,
    target: f64,
    avg: f64,
    /// learned clock difference between the two devices
    drift: f64,
    primed: bool,
    /// reads since it last ran dry
    dry_for: u32,
    fade: f32,
    pub underruns: u64,
    pub drops: u64,
}
impl AsyncFifo {
    /// `target`: frames that should be waiting right after a read.
    pub fn new(ch: usize, target: usize) -> Self {
        AsyncFifo { ch, buf: vec![vec![0.0; TAPS]; ch], pos: 0.0, target: target as f64, avg: target as f64, drift: 0.0, primed: false, dry_for: u32::MAX, fade: 0.0, underruns: 0, drops: 0 }
    }
    pub fn fill(&self) -> usize {
        (self.buf[0].len() as f64 - self.pos - TAPS as f64).max(0.0) as usize
    }
    /// Delay this buffer currently aims for, in frames.
    pub fn delay(&self) -> usize {
        self.target as usize
    }
    pub fn primed(&self) -> bool {
        self.primed
    }
    pub fn clear(&mut self) {
        for b in self.buf.iter_mut() {
            b.clear();
            b.resize(TAPS, 0.0);
        }
        self.pos = 0.0;
        self.primed = false;
        self.fade = 0.0;
    }
    pub fn push(&mut self, inter: &[f32]) {
        for (c, b) in self.buf.iter_mut().enumerate() {
            b.extend(inter.iter().skip(c).step_by(self.ch));
        }
        let limit = self.target * 2.0 + 4800.0;
        if self.fill() as f64 > limit {
            // a long stall: jump back to the wanted delay
            self.pos = self.buf[0].len() as f64 - TAPS as f64 - self.target;
            self.avg = self.target;
            self.fade = 0.0;
            self.drops += 1;
            self.compact();
        }
    }
    pub fn push_silence(&mut self, frames: usize) {
        let z = vec![0.0; frames * self.ch];
        self.push(&z);
    }
    fn compact(&mut self) {
        let drop = self.pos as usize;
        if drop >= 2048 {
            for b in self.buf.iter_mut() {
                b.drain(..drop);
            }
            self.pos -= drop as f64;
        }
    }
    /// Fills `out` (interleaved). Returns false when it had to hand out silence.
    pub fn pull(&mut self, out: &mut [f32]) -> bool {
        let n = out.len() / self.ch;
        if !self.primed {
            if (self.fill() as f64) < self.target + n as f64 {
                out.fill(0.0);
                self.dry_for = self.dry_for.saturating_add(1);
                return false;
            }
            // Sound came back right away, so it was late rather than over: this device needs a
            // little more slack. Good devices never get here and keep the shortest delay.
            if self.dry_for < 12 {
                self.target = (self.target + 240.0).min(2880.0);
            }
            self.primed = true;
            self.pos = self.buf[0].len() as f64 - TAPS as f64 - self.target - n as f64;
            self.avg = self.target;
            self.fade = 0.0;
        }
        let after = self.fill() as f64 - n as f64;
        self.avg += (after - self.avg) * 0.02;
        // Steer gently: at most a hundredth of a semitone in normal use, more only in an emergency
        let err = self.avg - self.target;
        let far = (err.abs() / 420.0).powi(3).min(6.0);
        self.drift = (self.drift + err * 1.2e-8 * n as f64 / 48_000.0).clamp(-0.001, 0.001);
        let ratio = 1.0 + (err * 1.0e-6 * (1.0 + far) + self.drift).clamp(-0.004, 0.004);
        if (self.fill() as f64) < n as f64 * ratio + 1.0 {
            // ran dry: fade out what is left
            let have = self.fill().min(n);
            for i in 0..n {
                for c in 0..self.ch {
                    let g = if i < have { 1.0 - i as f32 / have as f32 } else { 0.0 };
                    let idx = self.pos as usize + i + TAPS / 2 - 1;
                    out[i * self.ch + c] = self.buf[c].get(idx).copied().unwrap_or(0.0) * g * self.fade;
                }
            }
            let end = self.buf[0].len() - TAPS;
            self.pos = end as f64;
            self.primed = false;
            self.dry_for = 0;
            self.underruns += 1;
            self.compact();
            return false;
        }
        let t = table();
        for i in 0..n {
            let base = self.pos as usize;
            let fr = (self.pos - base as f64) * PHASES as f64;
            let ph = fr as usize;
            let a = (fr - ph as f64) as f32;
            let (r0, r1) = (&t[ph], &t[(ph + 1).min(PHASES)]);
            for c in 0..self.ch {
                let s = &self.buf[c][base..base + TAPS];
                let mut acc = 0.0f32;
                for k in 0..TAPS {
                    acc += s[k] * (r0[k] + (r1[k] - r0[k]) * a);
                }
                out[i * self.ch + c] = acc * self.fade;
            }
            if self.fade < 1.0 {
                self.fade = (self.fade + 1.0 / 240.0).min(1.0);
            }
            self.pos += ratio;
        }
        self.compact();
        true
    }
}
