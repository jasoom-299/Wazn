use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Band {
    /// peak | lowshelf | highshelf | lowpass | highpass | notch
    pub kind: String,
    pub freq: f32,
    pub gain: f32,
    pub q: f32,
    pub on: bool,
}
impl Default for Band {
    fn default() -> Self {
        Band { kind: "peak".into(), freq: 1000.0, gain: 0.0, q: 1.0, on: true }
    }
}

/// Ten bands spread like a graphic equaliser; every one can be dragged anywhere.
pub fn flat_bands() -> Vec<Band> {
    let f = [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
    f.iter()
        .enumerate()
        .map(|(i, f)| Band {
            kind: match i {
                0 => "lowshelf",
                9 => "highshelf",
                _ => "peak",
            }
            .into(),
            freq: *f,
            gain: 0.0,
            q: if i == 0 || i == 9 { 0.7 } else { 1.2 },
            on: true,
        })
        .collect()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct EqCfg {
    pub on: bool,
    pub preset: String,
    /// dB that keep a preset as loud as no equaliser at all, so comparing them is fair
    pub pre: f32,
    pub bands: Vec<Band>,
}
impl Default for EqCfg {
    fn default() -> Self {
        EqCfg { on: true, preset: "flat".into(), pre: 0.0, bands: flat_bands() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AiCfg {
    pub on: bool,
    /// light (RNNoise) | ultra (DeepFilterNet3)
    pub mode: String,
    pub strength: f32,
}
impl Default for AiCfg {
    fn default() -> Self {
        AiCfg { on: true, mode: "ultra".into(), strength: 95.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct GateCfg {
    pub on: bool,
    pub auto: bool,
    pub threshold: f32,
    pub depth: f32,
    pub hold: f32,
    pub release: f32,
}
impl Default for GateCfg {
    fn default() -> Self {
        GateCfg { on: false, auto: true, threshold: -45.0, depth: 40.0, hold: 180.0, release: 160.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct NrCfg {
    pub on: bool,
    pub background: f32,
    pub impact: f32,
}
impl Default for NrCfg {
    fn default() -> Self {
        NrCfg { on: true, background: 0.0, impact: 80.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct CompCfg {
    pub on: bool,
    /// true: the five values below are used as they are; false: `amount` sets them.
    pub manual: bool,
    pub amount: f32,
    pub threshold: f32,
    pub ratio: f32,
    pub attack: f32,
    pub release: f32,
    pub makeup: f32,
}
impl Default for CompCfg {
    fn default() -> Self {
        CompCfg { on: true, manual: false, amount: 40.0, threshold: -24.0, ratio: 3.0, attack: 8.0, release: 140.0, makeup: 6.0 }
    }
}
impl CompCfg {
    /// Values actually used: (threshold dB, ratio, attack ms, release ms, makeup dB)
    pub fn effective(&self) -> (f32, f32, f32, f32, f32) {
        if self.manual {
            (self.threshold, self.ratio.max(1.0), self.attack, self.release, self.makeup)
        } else {
            let a = (self.amount / 100.0).clamp(0.0, 1.0);
            let t = -12.0 - 20.0 * a;
            let r = 1.5 + 4.5 * a;
            // enough makeup to bring normal speech back up without raising peaks past the limiter
            (t, r, 8.0, 140.0, (-t - 10.0) * (1.0 - 1.0 / r) * 0.6)
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct MicCfg {
    pub gain: f32,
    pub mute: bool,
    pub eq: EqCfg,
    pub ai: AiCfg,
    pub gate: GateCfg,
    pub nr: NrCfg,
    pub comp: CompCfg,
    pub boost: f32,
}
impl Default for MicCfg {
    fn default() -> Self {
        MicCfg {
            gain: 0.0,
            mute: false,
            eq: EqCfg::default(),
            ai: AiCfg::default(),
            gate: GateCfg::default(),
            nr: NrCfg::default(),
            comp: CompCfg::default(),
            boost: 0.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SmartCfg {
    pub on: bool,
    /// quiet | balanced | loud
    pub mode: String,
}
impl Default for SmartCfg {
    fn default() -> Self {
        SmartCfg { on: false, mode: "balanced".into() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SpatialCfg {
    pub on: bool,
    pub width: f32,
    pub distance: f32,
}
impl Default for SpatialCfg {
    fn default() -> Self {
        SpatialCfg { on: false, width: 50.0, distance: 30.0 }
    }
}

/// Effects of one playback channel (game, chat, media, aux).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct FxCfg {
    pub on: bool,
    pub eq: EqCfg,
    pub smart: SmartCfg,
    pub spatial: SpatialCfg,
    /// AI noise cancellation on what others send you (meant for chat)
    pub denoise: bool,
    pub boost: f32,
}
