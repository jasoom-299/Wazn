use crate::cfg::Band;
use crate::SR;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}
impl Coefs {
    pub const IDENTITY: Coefs = Coefs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    pub fn design(kind: &str, freq: f32, gain: f32, q: f32) -> Coefs {
        let sr = SR as f64;
        let f = (freq as f64).clamp(10.0, sr * 0.49);
        let q = (q as f64).clamp(0.1, 30.0);
        let w = 2.0 * std::f64::consts::PI * f / sr;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        let a = 10f64.powf(gain as f64 / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            "lowshelf" => {
                let k = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * c + k),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                    a * ((a + 1.0) - (a - 1.0) * c - k),
                    (a + 1.0) + (a - 1.0) * c + k,
                    -2.0 * ((a - 1.0) + (a + 1.0) * c),
                    (a + 1.0) + (a - 1.0) * c - k,
                )
            }
            "highshelf" => {
                let k = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * c + k),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                    a * ((a + 1.0) + (a - 1.0) * c - k),
                    (a + 1.0) - (a - 1.0) * c + k,
                    2.0 * ((a - 1.0) - (a + 1.0) * c),
                    (a + 1.0) - (a - 1.0) * c - k,
                )
            }
            "highpass" => ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha),
            "lowpass" => ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha),
            "notch" => (1.0, -2.0 * c, 1.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha),
            _ => (1.0 + alpha * a, -2.0 * c, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * c, 1.0 - alpha / a),
        };
        Coefs { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    /// Magnitude in dB at a frequency (used by tests; the UI has the same formula).
    pub fn mag_db(&self, freq: f32) -> f32 {
        let w = 2.0 * std::f64::consts::PI * freq as f64 / SR as f64;
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        (10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).log10()) as f32
    }

    fn lerp(a: &Coefs, b: &Coefs, t: f64) -> Coefs {
        let l = |x: f64, y: f64| x + (y - x) * t;
        Coefs { b0: l(a.b0, b.b0), b1: l(a.b1, b.b1), b2: l(a.b2, b.b2), a1: l(a.a1, b.a1), a2: l(a.a2, b.a2) }
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    z1: f64,
    z2: f64,
}

struct Stage {
    cur: Coefs,
    target: Coefs,
    st: [State; 2],
}

/// Parametric equaliser for one or two channels, planar buffers.
pub struct Eq {
    stages: Vec<Stage>,
    pre: f32,
    pre_to: f32,
}
impl Default for Eq {
    fn default() -> Self {
        Self::new()
    }
}
impl Eq {
    pub fn new() -> Self {
        Eq { stages: Vec::new(), pre: 1.0, pre_to: 1.0 }
    }

    pub fn set(&mut self, on: bool, pre_db: f32, bands: &[Band]) {
        self.pre_to = if on { crate::db_to_lin(pre_db.clamp(-24.0, 12.0)) } else { 1.0 };
        while self.stages.len() < bands.len() {
            self.stages.push(Stage { cur: Coefs::IDENTITY, target: Coefs::IDENTITY, st: Default::default() });
        }
        for (i, s) in self.stages.iter_mut().enumerate() {
            s.target = match bands.get(i) {
                Some(b) if on && b.on && !(b.gain.abs() < 0.05 && matches!(b.kind.as_str(), "peak" | "lowshelf" | "highshelf")) => {
                    Coefs::design(&b.kind, b.freq, b.gain, b.q)
                }
                _ => Coefs::IDENTITY,
            };
        }
    }

    pub fn is_flat(&self) -> bool {
        self.stages.iter().all(|s| s.cur == Coefs::IDENTITY && s.target == Coefs::IDENTITY)
    }

    pub fn process(&mut self, chans: &mut [&mut [f32]]) {
        if self.pre != 1.0 || self.pre_to != 1.0 {
            for ch in chans.iter_mut() {
                let n = ch.len() as f32;
                for (i, v) in ch.iter_mut().enumerate() {
                    *v *= self.pre + (self.pre_to - self.pre) * (i as f32 + 1.0) / n;
                }
            }
            self.pre = self.pre_to;
        }
        const SUB: usize = 32;
        for s in self.stages.iter_mut() {
            if s.cur == Coefs::IDENTITY && s.target == Coefs::IDENTITY {
                s.st = Default::default();
                continue;
            }
            let moving = s.cur != s.target;
            let start = s.cur;
            for (ci, ch) in chans.iter_mut().enumerate().take(2) {
                let mut st = s.st[ci];
                let n = ch.len();
                let mut i = 0;
                let mut c = start;
                while i < n {
                    let e = (i + SUB).min(n);
                    if moving {
                        c = Coefs::lerp(&start, &s.target, e as f64 / n as f64);
                    }
                    for v in ch[i..e].iter_mut() {
                        let x = *v as f64;
                        let y = c.b0 * x + st.z1;
                        st.z1 = c.b1 * x - c.a1 * y + st.z2;
                        st.z2 = c.b2 * x - c.a2 * y;
                        *v = y as f32;
                    }
                    i = e;
                }
                // keep silent tails from turning into denormals
                if st.z1.abs() < 1e-20 {
                    st.z1 = 0.0;
                }
                if st.z2.abs() < 1e-20 {
                    st.z2 = 0.0;
                }
                s.st[ci] = st;
            }
            s.cur = s.target;
        }
    }
}
