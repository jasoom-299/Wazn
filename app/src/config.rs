use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use wazn_dsp::cfg::{EqCfg, FxCfg, MicCfg};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Channel {
    pub id: String,
    pub name: String,
    /// 0..1, the loudness in your own headphones
    pub vol: f32,
    pub mute: bool,
    /// friends hear this channel through your microphone
    pub share: bool,
    pub share_vol: f32,
    /// the output device of this channel. Empty = the headphones chosen for everything.
    pub out: String,
    pub fx: FxCfg,
}
impl Default for Channel {
    fn default() -> Self {
        Channel { id: String::new(), name: String::new(), vol: 1.0, mute: false, share: false, share_vol: 0.6, out: String::new(), fx: FxCfg::default() }
    }
}
fn chan(id: &str) -> Channel {
    let mut c = Channel { id: id.into(), ..Default::default() };
    if id == "game" {
        c.fx.eq.preset = "flat".into();
    }
    c
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Monitor {
    pub on: bool,
    pub vol: f32,
}
impl Default for Monitor {
    fn default() -> Self {
        Monitor { on: false, vol: 0.7 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Stream {
    pub on: bool,
    /// lower the shared sound while you speak
    pub duck: bool,
    pub duck_amount: f32,
    /// play the shared channels to friends even while the microphone is muted
    pub through_mute: bool,
}
impl Default for Stream {
    fn default() -> Self {
        Stream { on: true, duck: true, duck_amount: 50.0, through_mute: true }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Clips {
    pub on: bool,
    /// game: only while a game is running; always: the desktop too
    pub when: String,
    pub secs: u32,
    pub secs_short: u32,
    /// 0 = screen size
    pub height: u32,
    pub fps: u32,
    /// low | medium | high | ultra | custom
    pub quality: String,
    pub mbps: f32,
    /// h264 | hevc
    pub codec: String,
    /// auto | nvenc | amf | qsv | cpu
    pub encoder: String,
    pub monitor: u32,
    pub cursor: bool,
    pub mic: bool,
    pub separate: bool,
    pub folder: String,
    pub sound: bool,
    pub share_mb: u32,
}
impl Default for Clips {
    fn default() -> Self {
        Clips {
            on: false,
            when: "game".into(),
            secs: 60,
            secs_short: 15,
            height: 1080,
            fps: 60,
            quality: "high".into(),
            mbps: 20.0,
            codec: "h264".into(),
            encoder: "auto".into(),
            monitor: 0,
            cursor: true,
            mic: true,
            separate: false,
            folder: String::new(),
            sound: true,
            share_mb: 10,
        }
    }
}
impl Clips {
    pub fn bitrate(&self, screen_h: u32) -> f32 {
        if self.quality == "custom" {
            return self.mbps.clamp(1.0, 150.0);
        }
        let h = if self.height == 0 { screen_h } else { self.height.min(screen_h) } as f32;
        // 12 Mbps is a good 1080p60 H.264 picture; scale with the pixels and gently with the frame rate
        let px = (h / 1080.0).powf(1.6);
        let f = (self.fps as f32 / 60.0).powf(0.6);
        let q = match self.quality.as_str() {
            "low" => 6.0,
            "medium" => 12.0,
            "ultra" => 40.0,
            _ => 22.0,
        };
        let c = if self.codec == "h264" { 1.0 } else { 0.7 };
        (q * px * f * c).clamp(2.0, 150.0)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Preset {
    pub id: String,
    pub name: String,
    /// "mic" (whole microphone chain) or "eq" (any channel)
    pub kind: String,
    pub eq: Option<EqCfg>,
    pub mic: Option<MicCfg>,
}
impl Default for Preset {
    fn default() -> Self {
        Preset { id: String::new(), name: String::new(), kind: "eq".into(), eq: None, mic: None }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct General {
    pub startup: bool,
    pub start_hidden: bool,
    pub close_to_tray: bool,
    pub restore_volumes: bool,
    pub meters: bool,
    pub theme: String,
    /// a small note over the game when a shortcut did something
    pub notes: bool,
    /// the version whose news were shown
    pub seen: String,
}
impl Default for General {
    fn default() -> Self {
        General { startup: false, start_hidden: true, close_to_tray: true, restore_volumes: true, meters: true, theme: "auto".into(), notes: true, seen: String::new() }
    }
}

/// One button of the sound board. The sound itself is a file in the data folder, named after the id.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Sound {
    pub id: String,
    pub name: String,
    pub vol: f32,
    pub key: String,
    pub secs: f32,
}
impl Default for Sound {
    fn default() -> Self {
        Sound { id: String::new(), name: String::new(), vol: 1.0, key: String::new(), secs: 0.0 }
    }
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Board {
    /// loudness for friends and for yourself
    pub friends: f32,
    pub me: f32,
    pub list: Vec<Sound>,
}
impl Default for Board {
    fn default() -> Self {
        Board { friends: 0.7, me: 0.5, list: vec![] }
    }
}
/// Where the window was, in real pixels.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub max: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub lang: String,
    pub welcomed: bool,
    pub mic_device: String,
    /// where the finished voice goes (a virtual cable). Empty = found automatically.
    pub voice_out: String,
    pub voice_on: bool,
    pub headphones: String,
    /// a quiet output that apps are parked on while a channel has effects
    pub parking: String,
    pub monitor: Monitor,
    pub mic: MicCfg,
    pub channels: Vec<Channel>,
    /// -100 = game only, +100 = chat only
    pub chatmix: f32,
    pub stream: Stream,
    /// exe name (lower case) -> channel id, or "none" to leave the app alone
    pub apps: BTreeMap<String, String>,
    /// exe name -> equaliser preset for the game channel
    pub game_presets: BTreeMap<String, String>,
    pub presets: Vec<Preset>,
    pub board: Board,
    pub window: Place,
    pub clips: Clips,
    pub hotkeys: BTreeMap<String, String>,
    pub general: General,
}
impl Default for Config {
    fn default() -> Self {
        let hk = [("save", "Alt+F8"), ("save_short", "Alt+F7"), ("record", "Alt+F6"), ("mute", "Alt+F2"), ("share_game", "Alt+F3"), ("share_media", "Alt+F4x"), ("monitor", ""), ("show", ""), ("game_up", ""), ("game_down", ""), ("chat_up", ""), ("chat_down", ""), ("media_up", ""), ("media_down", ""), ("stop_sounds", "")];
        Config {
            version: 2,
            lang: "ar".into(),
            welcomed: false,
            mic_device: String::new(),
            voice_out: String::new(),
            voice_on: true,
            headphones: String::new(),
            parking: String::new(),
            monitor: Monitor::default(),
            mic: MicCfg::default(),
            channels: ["game", "chat", "media", "aux"].iter().map(|c| chan(c)).collect(),
            chatmix: 0.0,
            stream: Stream::default(),
            apps: BTreeMap::new(),
            game_presets: BTreeMap::new(),
            presets: Vec::new(),
            board: Board::default(),
            window: Place::default(),
            clips: Clips::default(),
            // Alt+F4 closes windows, so media sharing has no default key
            hotkeys: hk.iter().map(|(a, k)| (a.to_string(), if k.ends_with('x') { String::new() } else { k.to_string() })).collect(),
            general: General::default(),
        }
    }
}

impl Config {
    pub fn sanitize(&mut self) {
        for id in ["game", "chat", "media", "aux"] {
            if !self.channels.iter().any(|c| c.id == id) {
                self.channels.push(chan(id));
            }
        }
        for c in self.channels.iter_mut() {
            c.vol = c.vol.clamp(0.0, 1.0);
            c.share_vol = c.share_vol.clamp(0.0, 1.5);
        }
        for (k, v) in Config::default().hotkeys {
            self.hotkeys.entry(k).or_insert(v);
        }
        self.board.friends = self.board.friends.clamp(0.0, 1.0);
        self.board.me = self.board.me.clamp(0.0, 1.0);
        self.board.list.truncate(60);
        for s in self.board.list.iter_mut() {
            s.vol = s.vol.clamp(0.0, 1.5);
        }
        self.clips.secs = self.clips.secs.clamp(5, 1200);
        self.clips.secs_short = self.clips.secs_short.clamp(5, self.clips.secs);
        self.clips.fps = self.clips.fps.clamp(15, 240);
        self.chatmix = self.chatmix.clamp(-100.0, 100.0);
    }
    /// Every shortcut in use: the fixed ones and one per sound.
    pub fn all_keys(&self) -> BTreeMap<String, String> {
        let mut m = self.hotkeys.clone();
        for s in self.board.list.iter().filter(|s| !s.key.is_empty()) {
            m.insert(format!("sound:{}", s.id), s.key.clone());
        }
        m
    }
    pub fn channel(&self, id: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }
    /// Loudness of a channel in your headphones, chat mix included.
    pub fn own_gain(&self, id: &str) -> f32 {
        let Some(c) = self.channel(id) else { return 1.0 };
        if c.mute {
            return 0.0;
        }
        let m = self.chatmix / 100.0;
        let k = match id {
            "game" => 1.0 - m.max(0.0),
            "chat" => 1.0 + m.min(0.0),
            _ => 1.0,
        };
        c.vol * k
    }
}

/// Sets one value inside the configuration by path ("mic.gate.on", "channels.0.vol") and checks
/// that the result still makes sense.
pub fn set_path(cfg: &Config, path: &str, value: Value) -> Result<Config, String> {
    let mut v = serde_json::to_value(cfg).map_err(|e| e.to_string())?;
    {
        let mut at = &mut v;
        for part in path.split('.') {
            // exe names contain dots, so they travel as "name%2Eexe"
            let part = part.replace("%2E", ".");
            at = match at {
                Value::Array(a) => {
                    let i: usize = part.parse().map_err(|_| format!("bad index {part}"))?;
                    a.get_mut(i).ok_or(format!("no item {i}"))?
                }
                Value::Object(o) => o.entry(part).or_insert(Value::Null),
                _ => return Err(format!("cannot set {path}")),
            };
        }
        *at = value;
    }
    prune_nulls(&mut v);
    let mut c: Config = serde_json::from_value(v).map_err(|e| e.to_string())?;
    c.sanitize();
    Ok(c)
}
/// Setting a map entry to null removes it.
fn prune_nulls(v: &mut Value) {
    for k in ["apps", "game_presets"] {
        if let Some(Value::Object(o)) = v.get_mut(k) {
            o.retain(|_, x| !x.is_null());
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join("Wazn");
    let _ = std::fs::create_dir_all(&d);
    d
}
pub fn load() -> Config {
    let p = data_dir().join("config.json");
    let mut c = match std::fs::read(&p) {
        Ok(b) => match serde_json::from_slice::<Config>(&b) {
            Ok(c) => c,
            Err(_) => {
                // keep the unreadable file instead of throwing the person's settings away
                let _ = std::fs::rename(&p, data_dir().join("config.broken.json"));
                Config::default()
            }
        },
        Err(_) => Config::default(),
    };
    c.sanitize();
    c
}
pub fn save(c: &Config) -> std::io::Result<()> {
    let d = data_dir();
    let t = d.join("config.json.tmp");
    std::fs::write(&t, serde_json::to_vec_pretty(c)?)?;
    std::fs::rename(t, d.join("config.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn paths() {
        let c = Config::default();
        let c = set_path(&c, "mic.gate.on", json!(true)).unwrap();
        assert!(c.mic.gate.on);
        let c = set_path(&c, "channels.1.vol", json!(0.25)).unwrap();
        assert_eq!(c.channels[1].vol, 0.25);
        let c = set_path(&c, "apps.spotify%2Eexe", json!("media")).unwrap();
        assert_eq!(c.apps["spotify.exe"], "media");
        let c = set_path(&c, "apps.spotify%2Eexe", Value::Null).unwrap();
        assert!(c.apps.is_empty());
        assert!(set_path(&c, "channels.9.vol", json!(1)).is_err());
        assert!(set_path(&c, "channels.0.vol", json!("loud")).is_err());
        let c = set_path(&c, "chatmix", json!(50)).unwrap();
        assert!((c.own_gain("game") - 0.5).abs() < 1e-6 && (c.own_gain("chat") - 0.25).abs() < 1e-6);
        assert_eq!(c.hotkeys["share_media"], "");
    }
    #[test]
    fn old_or_partial_files_still_load() {
        let c: Config = serde_json::from_str(r#"{"lang":"en","mic":{"gain":3},"channels":[{"id":"chat","vol":0.4}]}"#).unwrap();
        let mut c = c;
        c.sanitize();
        assert_eq!(c.channels.len(), 4);
        assert_eq!(c.mic.gain, 3.0);
        assert!(c.mic.ai.on);
    }
    #[test]
    fn bitrates_are_sane() {
        let mut c = Clips::default();
        let a = c.bitrate(1440);
        c.height = 0;
        assert!(c.bitrate(1440) > a);
        c.fps = 30;
        assert!(c.bitrate(1080) < 22.0);
    }
}
