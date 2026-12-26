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

/// The strong network answers this many blocks late.
#[cfg(feature = "ultra")]
const LATE: usize = 3;
/// Blocks replayed to the network when it wakes, so that its memory fits the moment.
#[cfg(feature = "ultra")]
const REPLAY: usize = 8;

#[cfg(feature = "ultra")]
struct Ultra {
    df: df::tract::DfTract,
    /// recent input, oldest first
    past: std::collections::VecDeque<Vec<f32>>,
    /// a tiny network that listens while the big one sleeps
    ear: Light,
    ear_buf: Vec<f32>,
    asleep: bool,
    vigil: bool,
    calm: u32,
    low: f32,
    power: f32,
    hint: f32,
    shy: f32,
    floor: crate::dynamics::FloorTracker,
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
        Some(Ultra {
            df,
            past: (0..REPLAY + 1).map(|_| vec![0.0; BLOCK]).collect(),
            ear: Light::new(),
            ear_buf: vec![0.0; BLOCK],
            asleep: false,
            vigil: false,
            calm: 0,
            low: 0.0,
            power: 0.0,
            hint: 0.0,
            shy: 3.0,
            floor: Default::default(),
            inp: ndarray::Array2::zeros((1, BLOCK)),
            out: ndarray::Array2::zeros((1, BLOCK)),
            strength: -1.0,
            failed: false,
        })
    }

    /// Remember a block without working on it.
    fn note(&mut self, x: &[f32]) {
        let mut b = self.past.pop_front().unwrap_or_else(|| vec![0.0; BLOCK]);
        b.copy_from_slice(x);
        self.past.push_back(b);
    }

    fn run(&mut self, x: &[f32]) -> f32 {
        for (i, v) in x.iter().enumerate() {
            self.inp[[0, i]] = *v;
        }
        match self.df.process(self.inp.view(), self.out.view_mut()) {
            Ok(lsnr) => lsnr,
            Err(_) => {
                self.failed = true;
                0.0
            }
        }
    }

    /// The big network costs the same for silence as for speech, and most of a call is silence.
    /// So it only runs while something rises above the room, plus two thirds of a second. Because it answers
    /// 30 ms late anyway, waking it on the first sign of sound still catches the start of the word.
    fn process(&mut self, s: f32, x: &mut [f32]) -> f32 {
        if self.failed {
            return 1.0;
        }
        if (s - self.strength).abs() > 0.004 {
            self.strength = s;
            self.df.set_atten_lim(if s > 0.985 { 100.0 } else { 3.0 + 45.0 * s });
        }
        self.note(x);
        // Loudness without the rumble: fans and traffic wander a lot below 150 Hz, voices do not live there
        let mut p = 0.0f32;
        for v in x.iter() {
            self.low += (*v - self.low) * 0.02;
            let h = *v - self.low;
            p += h * h;
        }
        p /= x.len() as f32;
        self.power += (p - self.power) * 0.45;
        self.floor.feed(crate::lin_to_db(self.power.sqrt()));
        // a sudden start counts at once, slow swells through the average
        let above = crate::lin_to_db(self.power.max(p * 0.6).sqrt()) - self.floor.floor_db.max(-85.0);
        // How restless is this room when nobody speaks? Steady rooms get a very sharp ear (2.5 dB),
        // restless ones a duller one, so that the big network is not woken by every breeze.
        if self.asleep {
            let over = (above * 1.6 + 1.0).clamp(2.5, 7.0);
            self.shy = if over > self.shy { self.shy + (over - self.shy) * 0.05 } else { (self.shy - 0.004).max(2.5) };
        }
        if self.asleep && p == 0.0 && self.power < 1e-12 {
            // not even noise: the microphone is off or unplugged
            x.fill(0.0);
            return 0.0;
        }
        if self.asleep {
            self.ear_buf.copy_from_slice(x);
            let voice = self.ear.process(1.0, &mut self.ear_buf);
            self.hint += (voice - self.hint) * 0.4;
            if above < self.shy && self.hint < 0.25 {
                // what the network would do to plain room noise: turn it down by the chosen strength
                let g = if s > 0.985 { 0.0 } else { db_to_lin(-(3.0 + 45.0 * s)) };
                let old = &self.past[REPLAY - LATE];
                for (o, v) in x.iter_mut().zip(old) {
                    *o = v * g;
                }
                return 0.0;
            }
            self.asleep = false;
            self.calm = 0;
            self.hint = 0.0;
            for i in 0..REPLAY {
                let b = std::mem::take(&mut self.past[i]);
                self.run(&b);
                self.past[i] = b;
            }
        }
        let b = std::mem::take(&mut self.past[REPLAY]);
        let lsnr = self.run(&b);
        self.past[REPLAY] = b;
        if self.failed {
            return 1.0;
        }
        for (i, v) in x.iter_mut().enumerate() {
            *v = self.out[[0, i]];
        }
        let voice = ((lsnr + 10.0) / 20.0).clamp(0.0, 1.0);
        self.calm = if above < self.shy - 0.5 { self.calm + 1 } else { self.calm.saturating_sub(4) };
        // before nodding off, let the small network catch up and agree
        if self.calm > 30 {
            let b = std::mem::take(&mut self.past[REPLAY]);
            self.ear_buf.copy_from_slice(&b);
            self.past[REPLAY] = b;
            let v = self.ear.process(1.0, &mut self.ear_buf);
            self.hint += (v - self.hint) * 0.4;
            if self.calm > 65 && self.hint < 0.2 && !self.vigil {
                self.asleep = true;
            }
        }
        voice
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

    /// True while the strong network rests because nobody speaks.
    pub fn asleep(&self) -> bool {
        match &self.net {
            #[cfg(feature = "ultra")]
            Net::Ultra(n) => n.asleep,
            _ => false,
        }
    }

    /// Never let the strong network rest. For tests, to compare with.
    pub fn stay_awake(&mut self) {
        #[cfg(feature = "ultra")]
        if let Net::Ultra(n) = &mut self.net {
            n.vigil = true;
        }
    }

    /// Nobody hears the result right now (microphone muted): only keep up with the sound.
    pub fn skip(&mut self, x: &[f32]) {
        match &mut self.net {
            #[cfg(feature = "ultra")]
            Net::Ultra(n) => {
                n.note(x);
                n.asleep = true;
            }
            _ => {
                let _ = x;
            }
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
