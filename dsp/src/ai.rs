use crate::cfg::AiCfg;
use crate::{db_to_lin, BLOCK};
use nnnoiseless::DenoiseState;

struct Light {
    st: Box<DenoiseState<'static>>,
    inp: Vec<f32>,
    out: Vec<f32>,
    dry: Vec<f32>,
    g: f32,
    hold: u32,
}
impl Light {
    fn new() -> Self {
        Light { st: DenoiseState::new(), inp: vec![0.0; BLOCK], out: vec![0.0; BLOCK], dry: vec![0.0; BLOCK], g: 1.0, hold: 0 }
    }
    fn process(&mut self, s: f32, x: &mut [f32]) -> f32 {
        for (d, v) in self.inp.iter_mut().zip(x.iter()) {
            *d = (*v * 32768.0).clamp(-32768.0, 32767.0);
        }
        let vad = self.st.process_frame(&mut self.out, &self.inp);
        // The network leaves a little residue between words; close it down when nobody speaks.
        if vad > 0.35 {
            self.hold = 28;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        let target = if self.hold > 0 { 1.0 } else { db_to_lin(-20.0 * s) };
        let step = if target > self.g { 0.5 } else { 0.12 };
        let g0 = self.g;
        self.g += (target - self.g) * step;
        let g1 = self.g;
        for i in 0..BLOCK {
            let g = g0 + (g1 - g0) * (i as f32 + 1.0) / BLOCK as f32;
            let wet = self.out[i] / 32768.0 * g;
            let dry = self.dry[i]; // the network answers one block late
            self.dry[i] = x[i];
            x[i] = wet * s + dry * (1.0 - s);
        }
        vad
    }
}

#[cfg(feature = "ultra")]
struct Ultra {
    df: df::tract::DfTract,
    inp: ndarray::Array2<f32>,
    out: ndarray::Array2<f32>,
    strength: f32,
    failed: bool,
}
#[cfg(feature = "ultra")]
impl Ultra {
    fn new() -> Option<Self> {
        use df::tract::*;
        let rp = RuntimeParams::default_with_ch(1).with_atten_lim(100.0).with_thresholds(-15.0, 35.0, 35.0);
        let df = DfTract::new(DfParams::default(), &rp).ok()?;
        if df.hop_size != BLOCK || df.sr != crate::SR {
            return None;
        }
        Some(Ultra { df, inp: ndarray::Array2::zeros((1, BLOCK)), out: ndarray::Array2::zeros((1, BLOCK)), strength: -1.0, failed: false })
    }
    fn process(&mut self, s: f32, x: &mut [f32]) -> f32 {
        if self.failed {
            return 1.0;
        }
        if (s - self.strength).abs() > 0.004 {
            self.strength = s;
            self.df.set_atten_lim(if s > 0.985 { 100.0 } else { 3.0 + 45.0 * s });
        }
        for (i, v) in x.iter().enumerate() {
            self.inp[[0, i]] = *v;
        }
        match self.df.process(self.inp.view(), self.out.view_mut()) {
            Ok(lsnr) => {
                for (i, v) in x.iter_mut().enumerate() {
                    *v = self.out[[0, i]];
                }
                ((lsnr + 10.0) / 20.0).clamp(0.0, 1.0)
            }
            Err(_) => {
                self.failed = true;
                1.0
            }
        }
    }
}

enum Net {
    Off,
    Light(Light),
    #[cfg(feature = "ultra")]
    Ultra(Box<Ultra>),
}

/// A network built on another thread and handed over whole.
#[cfg(feature = "ultra")]
struct Parcel(Option<Box<Ultra>>);
// The network is created in one place, moved once, and from then on used by one thread only.
#[cfg(feature = "ultra")]
unsafe impl Send for Parcel {}

/// AI voice isolation. The network for the chosen mode is only in memory while it is used.
pub struct Isolator {
    net: Net,
    mode: String,
    #[cfg(feature = "ultra")]
    coming: Option<std::thread::JoinHandle<Parcel>>,
}
impl Default for Isolator {
    fn default() -> Self {
        Isolator {
            net: Net::Off,
            mode: String::new(),
            #[cfg(feature = "ultra")]
            coming: None,
        }
    }
}
impl Isolator {
    /// True while the strong network is still being prepared (the light one works meanwhile).
    pub fn loading(&self) -> bool {
        #[cfg(feature = "ultra")]
        return self.coming.is_some();
        #[cfg(not(feature = "ultra"))]
        false
    }

    /// How many samples late the running network answers, and which share of a knock it lets through.
    pub fn traits(&self) -> (usize, f32) {
        match &self.net {
            Net::Off => (0, 0.0),
            Net::Light(_) => (BLOCK, 0.9),
            #[cfg(feature = "ultra")]
            Net::Ultra(_) => (BLOCK * 3, 0.45),
        }
    }

    /// Returns the voice probability 0..1, or None when the isolation is off.
    pub fn process(&mut self, c: &AiCfg, x: &mut [f32]) -> Option<f32> {
        if !c.on {
            if !self.mode.is_empty() {
                self.net = Net::Off;
                self.mode.clear();
                #[cfg(feature = "ultra")]
                {
                    self.coming = None;
                }
            }
            return None;
        }
        if self.mode != c.mode {
            self.mode = c.mode.clone();
            #[cfg(feature = "ultra")]
            {
                self.coming = None;
                if c.mode == "ultra" {
                    // Loading takes a third of a second. Doing that here would cut the voice off.
                    self.coming = std::thread::Builder::new().stack_size(8 << 20).spawn(|| Parcel(Ultra::new().map(Box::new))).ok();
                }
            }
            if !matches!(self.net, Net::Light(_)) {
                self.net = Net::Light(Light::new());
            }
        }
        #[cfg(feature = "ultra")]
        if self.coming.as_ref().map(|h| h.is_finished()).unwrap_or(false) {
            if let Some(Ok(Parcel(Some(u)))) = self.coming.take().map(|h| h.join()) {
                self.net = Net::Ultra(u);
            }
        }
        let s = (c.strength / 100.0).clamp(0.0, 1.0);
        match &mut self.net {
            Net::Off => None,
            Net::Light(n) => Some(n.process(s, x)),
            #[cfg(feature = "ultra")]
            Net::Ultra(n) => Some(n.process(s, x)),
        }
    }
}
