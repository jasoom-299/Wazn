use crate::ai::Isolator;
use crate::cfg::{AiCfg, FxCfg, MicCfg};
use crate::dynamics::{Compressor, Gate, Leveler, Limiter};
use crate::eq::Eq;
use crate::reduce::{Background, Knock};
use crate::spatial::Spatial;
use crate::{db_to_lin, lin_to_db, peak, rms, BLOCK};

#[derive(Clone, Copy, Debug, Default)]
pub struct MicMeters {
    pub input: f32,
    pub output: f32,
    pub voice: f32,
    pub gate_open: bool,
    pub gate_threshold: f32,
    pub reduction: f32,
    pub hits: u32,
}

/// The whole microphone path: gain, knocks, steady noise, AI, gate, EQ, compressor, limiter.
pub struct MicChain {
    gain: f32,
    out_gain: f32,
    knock: Knock,
    background: Background,
    ai: Isolator,
    gate: Gate,
    eq: Eq,
    comp: Compressor,
    lim: Limiter,
    voice: f32,
    noise_db: f32,
    loud: u32,
    pub meters: MicMeters,
}
impl Default for MicChain {
    fn default() -> Self {
        MicChain {
            gain: 1.0,
            out_gain: 1.0,
            knock: Default::default(),
            background: Default::default(),
            ai: Default::default(),
            gate: Default::default(),
            eq: Default::default(),
            comp: Default::default(),
            lim: Limiter::new(-1.0),
            voice: 0.0,
            noise_db: -60.0,
            loud: 0,
            meters: Default::default(),
        }
    }
}
fn ramp(x: &mut [f32], from: &mut f32, to: f32) {
    let n = x.len() as f32;
    let a = *from;
    if a == 1.0 && to == 1.0 {
        return;
    }
    for (i, v) in x.iter_mut().enumerate() {
        *v *= a + (to - a) * (i as f32 + 1.0) / n;
    }
    *from = to;
}
impl MicChain {
    /// Call when the settings changed.
    pub fn configure(&mut self, c: &MicCfg) {
        self.eq.set(c.eq.on, c.eq.pre, &c.eq.bands);
    }

    /// `x` is one mono block. After this it is the voice that others hear.
    pub fn process(&mut self, c: &MicCfg, x: &mut [f32]) {
        debug_assert_eq!(x.len(), BLOCK);
        for v in x.iter_mut() {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        ramp(x, &mut self.gain, db_to_lin(c.gain));
        self.meters.input = peak(x);
        if c.mute && self.out_gain == 0.0 {
            // muted for good: silence costs nothing
            self.ai.skip(x);
            x.fill(0.0);
            self.voice = 0.0;
            self.lim.process(&mut [x]);
            self.meters = MicMeters { input: self.meters.input, gate_open: self.meters.gate_open, gate_threshold: self.meters.gate_threshold, hits: self.meters.hits, ..Default::default() };
            return;
        }
        let lvl = lin_to_db(rms(x));

        if c.nr.on && c.nr.background > 0.0 {
            self.background.process(c.nr.background, x);
        }
        let knocks = c.nr.on && c.nr.impact > 0.0 && c.ai.on;
        if knocks {
            self.knock.before(x);
        }
        match self.ai.process(&c.ai, x) {
            Some(v) => self.voice = v,
            None => {
                // no network running: call it a voice when it stays well above the room for a while
                if lvl < self.noise_db {
                    self.noise_db = lvl.max(-80.0);
                } else {
                    self.noise_db += 0.02;
                }
                self.loud = if lvl > self.noise_db + 14.0 { (self.loud + 1).min(30) } else { self.loud.saturating_sub(2) };
                self.voice = ((self.loud as f32 - 4.0) / 6.0).clamp(0.0, 1.0);
            }
        }
        if knocks {
            let (delay, leak) = self.ai.traits();
            self.knock.process(c.nr.impact, delay, leak, x);
        }
        self.gate.process(&c.gate, x);
        self.eq.process(&mut [x]);
        self.comp.process(&c.comp, x);
        ramp(x, &mut self.out_gain, if c.mute { 0.0 } else { db_to_lin(c.boost) });
        self.lim.process(&mut [x]);

        self.meters.output = peak(x);
        self.meters.voice = self.voice;
        self.meters.gate_open = self.gate.is_open();
        self.meters.gate_threshold = self.gate.threshold_now;
        self.meters.reduction = self.comp.reduction_db;
        self.meters.hits = self.knock.hits;
    }
}

/// Effects of a playback channel.
pub struct FxChain {
    eq: Eq,
    ai: Isolator,
    lev: Leveler,
    sp: Spatial,
    lim: Limiter,
    boost: f32,
    side: Vec<f32>,
    mid: Vec<f32>,
}
impl Default for FxChain {
    fn default() -> Self {
        FxChain {
            eq: Eq::new(),
            ai: Default::default(),
            lev: Default::default(),
            sp: Default::default(),
            lim: Limiter::new(-0.3),
            boost: 1.0,
            side: vec![0.0; BLOCK],
            mid: vec![0.0; BLOCK],
        }
    }
}
impl FxChain {
    pub fn configure(&mut self, c: &FxCfg) {
        self.eq.set(c.eq.on, c.eq.pre, &c.eq.bands);
    }
    pub fn process(&mut self, c: &FxCfg, l: &mut [f32], r: &mut [f32]) {
        if c.denoise {
            // voices sit in the middle, so clean the mono sum
            for i in 0..l.len() {
                self.mid[i] = 0.5 * (l[i] + r[i]);
            }
            let a = AiCfg { on: true, mode: "light".into(), strength: 95.0 };
            self.ai.process(&a, &mut self.mid);
            l.copy_from_slice(&self.mid);
            r.copy_from_slice(&self.mid);
        } else {
            let a = AiCfg { on: false, ..Default::default() };
            self.ai.process(&a, &mut self.side);
        }
        self.eq.process(&mut [l, r]);
        self.sp.process(&c.spatial, l, r);
        self.lev.process(c.smart.on, &c.smart.mode, &mut [l, r]);
        let from = self.boost;
        let to = db_to_lin(c.boost);
        let mut a = from;
        ramp(l, &mut a, to);
        let mut b = from;
        ramp(r, &mut b, to);
        self.boost = to;
        self.lim.process(&mut [l, r]);
    }
}
