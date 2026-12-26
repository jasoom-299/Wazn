use crate::cfg::{CompCfg, GateCfg};
use crate::{coef, db_to_lin, lin_to_db, SR};

const FS: f32 = SR as f32;

/// Fixed delay used for lookahead.
pub struct Delay {
    buf: Vec<f32>,
    pos: usize,
}
impl Delay {
    pub fn new(n: usize) -> Self {
        Delay { buf: vec![0.0; n.max(1)], pos: 0 }
    }
    #[inline]
    pub fn step(&mut self, x: f32) -> f32 {
        let y = self.buf[self.pos];
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        y
    }
    pub fn len(&self) -> usize {
        self.buf.len()
    }
    pub fn is_empty(&self) -> bool {
        false
    }
}

/// Follows the quietest level of the last few seconds: the room's noise floor.
pub struct FloorTracker {
    mins: [f32; 8],
    cur: f32,
    blocks: u32,
    idx: usize,
    pub floor_db: f32,
}
impl Default for FloorTracker {
    fn default() -> Self {
        FloorTracker { mins: [0.0; 8], cur: 0.0, blocks: 0, idx: 0, floor_db: -60.0 }
    }
}
impl FloorTracker {
    /// Feed the level of one 10 ms block.
    pub fn feed(&mut self, level_db: f32) {
        self.cur = self.cur.min(level_db);
        self.blocks += 1;
        if self.blocks >= 40 {
            self.mins[self.idx] = self.cur.max(-90.0);
            self.idx = (self.idx + 1) % self.mins.len();
            self.cur = 0.0;
            self.blocks = 0;
            let m = self.mins.iter().fold(0.0f32, |a, b| a.min(*b));
            self.floor_db += (m - self.floor_db) * 0.7;
        }
    }
}

/// Noise gate with hysteresis, hold and 5 ms of lookahead so word starts survive.
pub struct Gate {
    delay: Delay,
    env: f32,
    gain: f32,
    hold_left: usize,
    open: bool,
    floor: FloorTracker,
    pub threshold_now: f32,
}
impl Default for Gate {
    fn default() -> Self {
        Gate { delay: Delay::new(240), env: 0.0, gain: 1.0, hold_left: 0, open: true, floor: Default::default(), threshold_now: -45.0 }
    }
}
impl Gate {
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn process(&mut self, c: &GateCfg, x: &mut [f32]) {
        self.floor.feed(lin_to_db(crate::rms(x)));
        if !c.on {
            // keep the delay running so switching the gate on and off does not click
            for v in x.iter_mut() {
                *v = self.delay.step(*v);
            }
            self.gain = 1.0;
            self.open = true;
            return;
        }
        let thr = if c.auto { (self.floor.floor_db + 14.0).clamp(-65.0, -28.0) } else { c.threshold };
        self.threshold_now = thr;
        let open_l = db_to_lin(thr);
        let close_l = db_to_lin(thr - 5.0);
        let rel_env = coef(12.0, FS);
        let att = coef(1.2, FS);
        let rel = coef(c.release.max(5.0), FS);
        let hold = (c.hold.max(0.0) * 0.001 * FS) as usize;
        let shut = db_to_lin(-c.depth.clamp(0.0, 90.0));
        for v in x.iter_mut() {
            let a = v.abs();
            self.env = if a > self.env { a } else { a + (self.env - a) * rel_env };
            if self.env > open_l {
                self.open = true;
                self.hold_left = hold;
            } else if self.env < close_l {
                if self.hold_left > 0 {
                    self.hold_left -= 1;
                } else {
                    self.open = false;
                }
            }
            let target = if self.open { 1.0 } else { shut };
            let k = if target > self.gain { att } else { rel };
            self.gain = target + (self.gain - target) * k;
            *v = self.delay.step(*v) * self.gain;
        }
    }
}

/// Feed-forward compressor with a soft knee.
pub struct Compressor {
    env: f32,
    gr: f32,
    makeup: f32,
    pub reduction_db: f32,
}
impl Default for Compressor {
    fn default() -> Self {
        Compressor { env: 0.0, gr: 0.0, makeup: 0.0, reduction_db: 0.0 }
    }
}
impl Compressor {
    pub fn process(&mut self, c: &CompCfg, x: &mut [f32]) {
        let (thr, ratio, att_ms, rel_ms, makeup) = c.effective();
        if !c.on && self.gr.abs() < 0.01 && self.makeup.abs() < 0.01 {
            self.gr = 0.0;
            self.makeup = 0.0;
            self.reduction_db = 0.0;
            return;
        }
        let (want_makeup, slope) = if c.on { (makeup, 1.0 - 1.0 / ratio) } else { (0.0, 0.0) };
        let knee = 6.0f32;
        const STEP: usize = 16;
        let sub = FS / STEP as f32;
        let att = coef(att_ms.max(0.1), sub);
        let rel = coef(rel_ms.max(5.0), sub);
        let env_k = coef(5.0, FS);
        let mk = coef(60.0, sub);
        let mut deepest = 0.0f32;
        for chunk in x.chunks_mut(STEP) {
            for v in chunk.iter() {
                let p = v * v;
                self.env = p + (self.env - p) * env_k;
            }
            let lvl = 10.0 * self.env.max(1e-12).log10() + 3.0;
            let over = lvl - thr;
            let want = if over <= -knee / 2.0 {
                0.0
            } else if over >= knee / 2.0 {
                -slope * over
            } else {
                let t = over + knee / 2.0;
                -slope * t * t / (2.0 * knee)
            };
            let k = if want < self.gr { att } else { rel };
            let before = self.gr + self.makeup;
            self.gr = want + (self.gr - want) * k;
            self.makeup = want_makeup + (self.makeup - want_makeup) * mk;
            deepest = deepest.min(self.gr);
            let g0 = db_to_lin(before);
            let g1 = db_to_lin(self.gr + self.makeup);
            let n = chunk.len() as f32;
            for (i, v) in chunk.iter_mut().enumerate() {
                *v *= g0 + (g1 - g0) * (i as f32 + 1.0) / n;
            }
        }
        self.reduction_db = -deepest;
    }
}

/// Linked limiter with 1.5 ms lookahead. Output never exceeds the ceiling.
pub struct Limiter {
    delays: [Delay; 2],
    win: std::collections::VecDeque<(u64, f32)>,
    n: u64,
    gain: f32,
    ceiling: f32,
}
const LIM_LA: usize = 72;
impl Limiter {
    pub fn new(ceiling_db: f32) -> Self {
        Limiter { delays: [Delay::new(LIM_LA), Delay::new(LIM_LA)], win: Default::default(), n: 0, gain: 1.0, ceiling: db_to_lin(ceiling_db) }
    }
    pub fn process(&mut self, chans: &mut [&mut [f32]]) {
        let len = chans[0].len();
        let rel = coef(80.0, FS);
        let att = coef(0.35, FS);
        for i in 0..len {
            let mut p = 0.0f32;
            for c in chans.iter() {
                p = p.max(c[i].abs());
            }
            if !p.is_finite() {
                p = 0.0;
            }
            // sliding maximum over the lookahead window
            while matches!(self.win.back(), Some((_, v)) if *v <= p) {
                self.win.pop_back();
            }
            self.win.push_back((self.n, p));
            while matches!(self.win.front(), Some((t, _)) if *t + (LIM_LA as u64) < self.n) {
                self.win.pop_front();
            }
            self.n += 1;
            let m = self.win.front().map(|x| x.1).unwrap_or(0.0);
            let want = if m > self.ceiling { self.ceiling / m } else { 1.0 };
            let k = if want < self.gain { att } else { rel };
            self.gain = want + (self.gain - want) * k;
            for (ci, c) in chans.iter_mut().enumerate() {
                let x = if c[i].is_finite() { c[i] } else { 0.0 };
                let y = self.delays[ci].step(x) * self.gain;
                c[i] = y.clamp(-self.ceiling, self.ceiling);
            }
        }
    }
}

/// "Smart volume": brings quiet passages up and loud ones down.
#[derive(Default)]
pub struct Leveler {
    env: f32,
    gain_db: f32,
}
impl Leveler {
    pub fn process(&mut self, on: bool, mode: &str, chans: &mut [&mut [f32]]) {
        if !on && self.gain_db.abs() < 0.05 {
            self.gain_db = 0.0;
            return;
        }
        let (target, max_up, max_down) = match mode {
            "quiet" => (-30.0, 6.0, 24.0),
            "loud" => (-15.0, 18.0, 12.0),
            _ => (-22.0, 12.0, 18.0),
        };
        let len = chans[0].len();
        const STEP: usize = 48;
        let sub = FS / STEP as f32;
        let mut i = 0;
        while i < len {
            let e = (i + STEP).min(len);
            let mut p = 0.0;
            for c in chans.iter() {
                p += c[i..e].iter().map(|v| v * v).sum::<f32>();
            }
            p /= ((e - i) * chans.len()) as f32;
            // loud sounds are noticed fast, silence slowly
            let k = if p > self.env { coef(20.0, sub) } else { coef(700.0, sub) };
            self.env = p + (self.env - p) * k;
            let lvl = 10.0 * self.env.max(1e-12).log10();
            let want = if !on {
                0.0
            } else if lvl < -58.0 {
                self.gain_db // nothing playing: hold, do not pump up hiss
            } else {
                (target - lvl).clamp(-max_down, max_up) * 0.85
            };
            let gk = if want < self.gain_db { coef(25.0, sub) } else { coef(900.0, sub) };
            let g0 = db_to_lin(self.gain_db);
            self.gain_db = want + (self.gain_db - want) * gk;
            let g1 = db_to_lin(self.gain_db);
            let n = (e - i) as f32;
            for c in chans.iter_mut() {
                for (j, v) in c[i..e].iter_mut().enumerate() {
                    *v *= g0 + (g1 - g0) * (j as f32 + 1.0) / n;
                }
            }
            i = e;
        }
    }
}
