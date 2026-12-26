use crate::cfg::SpatialCfg;
use crate::dynamics::Delay;
use crate::{coef, SR};

/// Wider, out-of-the-head stage for headphones: stronger sides, a soft cross-feed with the
/// delay a real head causes, and a few early reflections for distance.
pub struct Spatial {
    side_lp: f32,
    x_lp: [f32; 2],
    x_dl: [Delay; 2],
    r_dl: [Delay; 4],
    r_lp: [f32; 2],
    mix: f32,
}
impl Default for Spatial {
    fn default() -> Self {
        Spatial {
            side_lp: 0.0,
            x_lp: [0.0; 2],
            x_dl: [Delay::new(13), Delay::new(13)],
            r_dl: [Delay::new(541), Delay::new(613), Delay::new(853), Delay::new(797)],
            r_lp: [0.0; 2],
            mix: 0.0,
        }
    }
}
impl Spatial {
    pub fn process(&mut self, c: &SpatialCfg, l: &mut [f32], r: &mut [f32]) {
        let want = if c.on { 1.0 } else { 0.0 };
        if !c.on && self.mix < 0.001 {
            self.mix = 0.0;
            return;
        }
        let fs = SR as f32;
        let w = (c.width / 100.0).clamp(0.0, 1.0);
        let d = (c.distance / 100.0).clamp(0.0, 1.0);
        let k_side = 1.0 - coef(1000.0 / (2.0 * std::f32::consts::PI * 250.0), fs);
        let k_x = 1.0 - coef(1000.0 / (2.0 * std::f32::consts::PI * 700.0), fs);
        let k_r = 1.0 - coef(1000.0 / (2.0 * std::f32::consts::PI * 4000.0), fs);
        let km = coef(15.0, fs);
        let side_g = 1.0 + 0.9 * w;
        let xg = 0.22;
        let rg = 0.32 * d;
        let norm = 1.0 / (1.0 + 0.25 * w + 0.30 * d);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let (x, y) = (*a, *b);
            self.mix = want + (self.mix - want) * km;
            let mid = 0.5 * (x + y);
            let side = 0.5 * (x - y);
            self.side_lp += (side - self.side_lp) * k_side;
            let s = self.side_lp + (side - self.side_lp) * side_g;
            let (mut ol, mut or) = (mid + s, mid - s);
            self.x_lp[0] += (x - self.x_lp[0]) * k_x;
            self.x_lp[1] += (y - self.x_lp[1]) * k_x;
            let cl = self.x_dl[0].step(self.x_lp[1]);
            let cr = self.x_dl[1].step(self.x_lp[0]);
            ol += cl * xg;
            or += cr * xg;
            let e1 = self.r_dl[0].step(x) + 0.7 * self.r_dl[2].step(y);
            let e2 = self.r_dl[1].step(y) + 0.7 * self.r_dl[3].step(x);
            self.r_lp[0] += (e1 - self.r_lp[0]) * k_r;
            self.r_lp[1] += (e2 - self.r_lp[1]) * k_r;
            ol += self.r_lp[0] * rg;
            or += self.r_lp[1] * rg;
            *a = x + (ol * norm - x) * self.mix;
            *b = y + (or * norm - y) * self.mix;
        }
    }
}
