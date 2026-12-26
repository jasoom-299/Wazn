//! Watches which programs make sound, sets their loudness, and gives the audio thread what it needs.
use crate::config::Config;
use crate::core::Core;
use crate::engine::{self, get, ChanParams, Msg, Params, CHANNELS};
use crate::win::audio::{self, Dev, Session};
use crate::win::policy::Policy;
use crate::win::proc;
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wazn_dsp::cfg::FxCfg;
use windows::Win32::Media::Audio::{eCapture, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator};

pub enum Cmd {
    /// a fader moved
    Levels,
    /// anything else in the settings changed
    Config,
    Master { vol: Option<f32>, mute: Option<bool> },
    /// one program on its own, next to its channel fader
    App { exe: String, vol: Option<f32>, mute: Option<bool> },
    /// give every program its normal output back
    ResetRouting,
    Quit(std::sync::mpsc::Sender<()>),
}

#[derive(Clone, serde::Serialize, PartialEq)]
pub struct AppInfo {
    pub exe: String,
    pub name: String,
    pub icon: Option<String>,
    pub channel: String,
    pub active: bool,
    pub guessed: bool,
    pub vol: f32,
    pub muted: bool,
}

struct Known {
    exe: String,
    path: String,
    name: String,
    icon: Option<String>,
}

pub struct Watcher {
    core: Arc<Core>,
    en: IMMDeviceEnumerator,
    known: HashMap<u32, Known>,
    sess: Vec<(Session, String, usize)>,
    bell: Option<Arc<std::sync::atomic::AtomicBool>>,
    listed: Option<Instant>,
    /// which of the wanted programs are helpers of another one, for the last set that was looked at
    family: (Vec<u32>, Vec<u32>),
    last_meters: String,
    still: u32,
    outs: Vec<Dev>,
    mics: Vec<Dev>,
    policy: Option<Policy>,
    /// Loudness each program has of its own, as set in the Windows mixer. Our faders multiply it, so
    /// starting Wazn changes nothing by itself. Saved to disk, so a crash cannot lose it.
    original: BTreeMap<String, (f32, bool)>,
    /// programs we sent to another output: name -> device. The silent one for effects, or the
    /// headphones chosen in Wazn when they are not the Windows default.
    parked: BTreeMap<String, String>,
    /// process -> (name, true when it plays into the silent output)
    parked_pids: HashMap<u32, (String, bool)>,
    captures: HashMap<u32, usize>,
    failed: HashMap<u32, (Instant, u32)>,
    levels: HashMap<u32, f32>,
    /// loudness we last gave each session; anything else means somebody changed it in Windows
    given: HashMap<String, (f32, bool)>,
    sent: Option<Params>,
    master: Option<(String, IAudioEndpointVolume)>,
    last_apps: Vec<AppInfo>,
    last_state: serde_json::Value,
    pub game: Option<String>,
    preset_for: String,
    /// what a game's own preset replaced: (what we put in, what was there before)
    before: Option<(FxCfg, FxCfg)>,
    last_trial: serde_json::Value,
}

/// Windows' own beeps and notifications. They have no program of their own.
pub const SYSTEM: &str = "#system";
const SYSTEM_PID: u32 = u32::MAX;

fn state_file() -> std::path::PathBuf {
    crate::config::data_dir().join("restore.json")
}
#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
struct Saved {
    original: BTreeMap<String, (f32, bool)>,
    parked: BTreeMap<String, String>,
}

pub fn is_cable_input(n: &str) -> bool {
    let n = n.to_lowercase();
    n.contains("cable input") || n.contains("cable-a input") || n.contains("cable-b input") || n.contains("wazn")
}
/// The microphone name friends' programs must select for a given cable input.
pub fn cable_partner<'a>(out: &str, mics: &'a [Dev]) -> Option<&'a Dev> {
    let o = out.to_lowercase();
    // "CABLE Input (VB-Audio Virtual Cable)" <-> "CABLE Output (VB-Audio Virtual Cable)"
    let want = o.replace("input", "output");
    mics.iter().find(|m| m.name.to_lowercase() == want).or_else(|| {
        let head = want.split('(').next().unwrap_or("").trim().to_string();
        mics.iter().find(|m| m.name.to_lowercase().starts_with(&head))
    })
}
/// Outputs that nobody listens to and that do not lead to a microphone.
pub fn parking_rank(n: &str) -> Option<u8> {
    let l = n.to_lowercase();
    if l.contains("steam streaming speakers") {
        Some(0)
    } else if l.contains("hi-fi cable") || l.contains("hifi") || l.contains("cable-c input") || l.contains("cable-d input") {
        Some(1)
    } else if l.contains("spdif") || l.contains("s/pdif") || l.contains("digital output") || l.contains("optical") {
        Some(2)
    } else {
        None
    }
}

impl Watcher {
    pub fn new(core: Arc<Core>) -> windows::core::Result<Watcher> {
        let saved: Saved = std::fs::read(state_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let en = audio::enumerator()?;
        Ok(Watcher {
            core,
            bell: audio::device_bell(&en),
            listed: None,
            family: Default::default(),
            last_meters: String::new(),
            still: 0,
            en,
            known: HashMap::new(),
            sess: vec![],
            outs: vec![],
            mics: vec![],
            policy: Policy::new(),
            original: saved.original,
            parked: saved.parked,
            parked_pids: HashMap::new(),
            captures: HashMap::new(),
            failed: HashMap::new(),
            levels: HashMap::new(),
            given: HashMap::new(),
            sent: None,
            master: None,
            last_apps: vec![],
            last_state: json!(null),
            game: None,
            preset_for: String::new(),
            before: None,
            last_trial: json!(null),
        })
    }

    pub fn run(mut self, rx: Receiver<Cmd>) {
        let mut next_full = Instant::now();
        loop {
            // meters move 20 times a second in front of you, 8 times on a second screen, never when
            // the window is minimised or closed
            let look = proc::look(self.core.hwnd.load(Relaxed));
            let visible = look > 0 && self.core.visible.load(Relaxed);
            let step = Duration::from_millis(if !visible { 2000 } else if look > 1 { 50 } else { 125 });
            let wait = step.min(next_full.saturating_duration_since(Instant::now())).max(Duration::from_millis(1));
            let mut full = false;
            match rx.recv_timeout(wait) {
                Ok(Cmd::Levels) => {
                    while let Ok(c) = rx.try_recv() {
                        match c {
                            Cmd::Levels => {}
                            Cmd::Quit(tx) => return self.quit(tx),
                            c => full |= self.handle(c),
                        }
                    }
                    self.apply_levels();
                    self.send_params();
                }
                Ok(Cmd::Quit(tx)) => return self.quit(tx),
                Ok(c) => full |= self.handle(c),
                Err(RecvTimeoutError::Timeout) => {}
                Err(_) => return,
            }
            if full || Instant::now() >= next_full {
                self.refresh();
                next_full = Instant::now() + Duration::from_millis(if visible { 1000 } else { 2000 });
                self.core.maybe_save();
            }
            if visible {
                self.emit_meters();
            }
        }
    }

    fn handle(&mut self, c: Cmd) -> bool {
        match c {
            Cmd::Master { vol, mute } => {
                if let Some((_, v)) = &self.master {
                    unsafe {
                        if let Some(x) = vol {
                            let _ = v.SetMasterVolumeLevelScalar(x.clamp(0.0, 1.0), std::ptr::null());
                        }
                        if let Some(m) = mute {
                            let _ = v.SetMute(m, std::ptr::null());
                        }
                    }
                }
                false
            }
            Cmd::App { exe, vol, mute } => {
                let o = self.original.entry(exe).or_insert((1.0, false));
                if let Some(v) = vol {
                    o.0 = v.clamp(0.0, 1.0);
                }
                if let Some(m) = mute {
                    o.1 = m;
                }
                self.apply_levels();
                mute.is_some()
            }
            Cmd::ResetRouting => {
                if let Some(p) = &self.policy {
                    let _ = p.clear_all();
                }
                self.parked.clear();
                self.parked_pids.clear();
                self.save_state();
                true
            }
            _ => true,
        }
    }

    fn quit(mut self, tx: std::sync::mpsc::Sender<()>) {
        self.undo_game_preset();
        let cfg = self.core.config();
        self.release_all();
        if cfg.general.restore_volumes {
            for (s, exe, _) in &self.sess {
                if let Some((v, m)) = self.original.get(exe) {
                    unsafe {
                        let _ = s.vol.SetMasterVolume(*v, std::ptr::null());
                        let _ = s.vol.SetMute(*m, std::ptr::null());
                    }
                }
            }
            // programs that are closed now keep our loudness in Windows; remember them for next time
            let open: HashSet<String> = self.sess.iter().map(|s| s.1.clone()).collect();
            self.original.retain(|k, _| !open.contains(k));
        }
        self.save_state();
        let _ = tx.send(());
    }

    fn save_state(&self) {
        let s = Saved { original: self.original.clone(), parked: self.parked.clone() };
        if let Ok(b) = serde_json::to_vec(&s) {
            let _ = std::fs::write(state_file(), b);
        }
    }

    fn release_all(&mut self) {
        if let Some(p) = &self.policy {
            for pid in self.parked_pids.keys() {
                let _ = p.set(*pid, None);
            }
        }
        for (exe, _) in self.parked_pids.values() {
            self.parked.remove(exe);
        }
        self.parked_pids.clear();
    }

    fn chan_of(cfg: &Config, exe: &str, path: &str) -> (String, bool) {
        match cfg.apps.get(exe) {
            Some(c) => (c.clone(), false),
            None => (crate::classify::channel(exe, path).to_string(), true),
        }
    }

    fn voice_out<'a>(&'a self, cfg: &Config) -> Option<&'a Dev> {
        if !cfg.voice_out.is_empty() {
            return self.outs.iter().find(|d| d.id == cfg.voice_out);
        }
        self.outs.iter().find(|d| is_cable_input(&d.name) && !d.name.to_lowercase().contains("16"))
    }
    fn headphones<'a>(&'a self, cfg: &Config) -> Option<&'a Dev> {
        let vo = self.voice_out(cfg).map(|d| d.id.clone());
        self.outs
            .iter()
            .find(|d| !cfg.headphones.is_empty() && d.id == cfg.headphones)
            .or_else(|| self.outs.iter().find(|d| d.default && Some(&d.id) != vo.as_ref()))
            .or_else(|| self.outs.iter().find(|d| Some(&d.id) != vo.as_ref() && !is_cable_input(&d.name)))
    }
    fn parking<'a>(&'a self, cfg: &Config) -> Option<&'a Dev> {
        let vo = self.voice_out(cfg).map(|d| d.id.clone());
        let hp = self.headphones(cfg).map(|d| d.id.clone());
        let used = |d: &Dev| cfg.channels.iter().any(|c| c.out == d.id);
        let free = |d: &&Dev| Some(&d.id) != vo.as_ref() && Some(&d.id) != hp.as_ref() && !d.default && !used(d);
        if !cfg.parking.is_empty() {
            return self.outs.iter().filter(free).find(|d| d.id == cfg.parking);
        }
        self.outs.iter().filter(free).filter_map(|d| parking_rank(&d.name).map(|r| (r, d))).min_by_key(|x| x.0).map(|x| x.1)
    }

    /// Where a channel is heard: its own output if it has one, otherwise the headphones.
    fn ear<'a>(&'a self, cfg: &Config, i: usize) -> Option<&'a Dev> {
        let own = &cfg.channels[i].out;
        self.outs.iter().find(|d| !own.is_empty() && d.id == *own).or_else(|| self.headphones(cfg))
    }

    fn refresh(&mut self) {
        let cfg = self.core.config();
        // reading the device names is the dearest part, so only when something changed
        let rang = self.bell.as_ref().map(|b| b.swap(false, Relaxed)).unwrap_or(true);
        if rang || self.listed.map(|t| t.elapsed().as_secs() >= 30).unwrap_or(true) {
            self.outs = audio::list(&self.en, eRender);
            self.mics = audio::list(&self.en, eCapture);
            self.listed = Some(Instant::now());
        }

        // --- programs ---
        let me = std::process::id();
        let mut list = vec![];
        let sessions = audio::sessions(&self.en);
        let live: HashSet<u32> = sessions.iter().map(|s| s.pid).collect();
        self.known.retain(|p, _| live.contains(p) || *p == SYSTEM_PID);
        self.failed.retain(|p, _| live.contains(p));
        for mut s in sessions {
            if s.system {
                s.pid = SYSTEM_PID;
                self.known.entry(SYSTEM_PID).or_insert_with(|| Known { exe: SYSTEM.into(), path: String::new(), name: SYSTEM.into(), icon: None });
            }
            if s.pid == me || s.pid == 0 {
                continue;
            }
            if !self.known.contains_key(&s.pid) {
                let path = proc::path(s.pid).unwrap_or_default();
                let exe = path.rsplit('\\').next().unwrap_or("").to_lowercase();
                if exe.is_empty() {
                    continue;
                }
                #[cfg(feature = "dev")]
                let nice = crate::win::fake::path(s.pid).map(|f| f.1.to_string()).or_else(|| proc::description(&path));
                #[cfg(not(feature = "dev"))]
                let nice = proc::description(&path);
                let nice = nice.unwrap_or_else(|| exe.trim_end_matches(".exe").to_string());
                let icon = proc::icon(&path);
                self.known.insert(s.pid, Known { exe, path, name: nice, icon });
            }
            let k = &self.known[&s.pid];
            if k.exe == "ffmpeg.exe" || k.exe == "wazn-clip.exe" || k.exe == "audiodg.exe" {
                continue;
            }
            // our own window plays clip previews through a helper process
            if k.exe == "msedgewebview2.exe" && self.core.owns_webview(s.pid) {
                continue;
            }
            let (ch, _) = Self::chan_of(&cfg, &k.exe, &k.path);
            let idx = cfg.channels.iter().position(|c| c.id == ch).unwrap_or(usize::MAX);
            list.push((s, k.exe.clone(), idx));
        }
        self.sess = list;
        let keys: HashSet<&String> = self.sess.iter().map(|s| &s.0.key).collect();
        self.given.retain(|k, _| keys.contains(k));

        self.track_game(&cfg);
        self.route(&cfg);
        self.apply_levels();
        self.send_params();
        self.captures(&cfg);
        self.emit_state(&cfg);
        self.core.clips_game(self.game.clone());
    }

    /// Is a game running, and does it have its own equaliser preset?
    fn track_game(&mut self, cfg: &Config) {
        let (fg, full) = proc::foreground();
        let mut game = None;
        for (s, exe, idx) in self.sess.iter().filter(|s| s.0.pid != SYSTEM_PID) {
            if cfg.channels.get(*idx).map(|c| c.id == "game").unwrap_or(false) {
                game = Some((exe.clone(), s.pid));
                if s.pid == fg {
                    break;
                }
            }
        }
        if game.is_none() && full && fg != 0 && fg != std::process::id() {
            // a game that has not made a sound yet
            let path = proc::path(fg).unwrap_or_default();
            let exe = path.rsplit('\\').next().unwrap_or("").to_lowercase();
            if !exe.is_empty() && Self::chan_of(cfg, &exe, &path).0 == "game" {
                game = Some((exe, fg));
            }
        }
        let exe = game.as_ref().map(|g| g.0.clone()).unwrap_or_default();
        self.game = game.map(|(e, p)| self.known.get(&p).map(|k| k.name.clone()).unwrap_or_else(|| e.trim_end_matches(".exe").to_string()));
        if exe != self.preset_for {
            self.preset_for = exe.clone();
            // the last game is over: its preset goes with it
            self.undo_game_preset();
            if let Some(p) = cfg.game_presets.get(&exe) {
                self.before = self.core.apply_game_preset(p, self.parking(cfg).is_some());
                if self.before.is_some() {
                    self.core.emit(json!({"ev": "game_preset", "preset": p, "exe": exe}));
                    self.core.note_game(p);
                }
            }
        }
    }
    fn undo_game_preset(&mut self) {
        if let Some((put, was)) = self.before.take() {
            self.core.restore_game_fx(&put, was);
        }
    }

    fn fx_live(&self, cfg: &Config, i: usize) -> bool {
        cfg.channels[i].fx.on && self.policy.is_some() && self.parking(cfg).is_some() && self.headphones(cfg).is_some()
    }

    fn route(&mut self, cfg: &Config) {
        if self.policy.is_none() {
            return;
        }
        let park = self.parking(cfg).map(|d| d.id.clone());
        // for each channel: the output its programs must play into, None = the Windows default
        let goal: Vec<Option<(String, bool)>> = (0..cfg.channels.len())
            .map(|i| match &park {
                Some(p) if self.fx_live(cfg, i) => Some((p.clone(), true)),
                // only what the person chose; without a choice programs follow Windows
                _ if cfg.headphones.is_empty() && cfg.channels[i].out.is_empty() => None,
                _ => self.ear(cfg, i).filter(|d| !d.default && !is_cable_input(&d.name)).map(|d| (d.id.clone(), false)),
            })
            .collect();
        let Some(pol) = &self.policy else { return };
        let mut changed = false;
        let mut now: HashMap<u32, (String, bool)> = HashMap::new();
        for (s, exe, idx) in self.sess.iter().filter(|s| s.0.pid != SYSTEM_PID) {
            if let Some((dev, fx)) = goal.get(*idx).cloned().flatten() {
                if self.parked_pids.get(&s.pid).map(|p| &p.0) != Some(exe) || self.parked.get(exe) != Some(&dev) {
                    if pol.set(s.pid, Some(&dev)).is_err() {
                        continue;
                    }
                    self.parked.insert(exe.clone(), dev);
                    changed = true;
                }
                now.insert(s.pid, (exe.clone(), fx));
            } else if self.parked_pids.contains_key(&s.pid) || self.parked.contains_key(exe) {
                // also covers programs left behind by an earlier crash
                let _ = pol.set(s.pid, None);
                changed = true;
                let still = now.values().any(|e| e.0 == *exe);
                if !still {
                    self.parked.remove(exe);
                }
            }
        }
        self.parked_pids = now;
        if changed {
            self.save_state();
            self.core.guard(!self.parked.is_empty());
        }
    }

    fn apply_levels(&mut self) {
        let cfg = self.core.config();
        let share = |i: usize| cfg.stream.on && cfg.channels[i].share;
        let mut new_original = false;
        for (s, exe, idx) in &self.sess {
            let Some(c) = cfg.channels.get(*idx) else { continue };
            let fx = self.parked_pids.get(&s.pid).map(|p| p.1).unwrap_or(false);
            let own = cfg.own_gain(&c.id);
            unsafe {
                let cur = s.vol.GetMasterVolume().unwrap_or(1.0);
                let cur_m = s.vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                match (self.original.get(exe), self.given.get(&s.key)) {
                    (None, _) => {
                        self.original.insert(exe.clone(), (cur, cur_m));
                        new_original = true;
                    }
                    (Some(o), Some(g)) if (cur - g.0).abs() > 0.015 || cur_m != g.1 => {
                        // changed in the Windows mixer (or by the program): that is its new own setting
                        let k = if fx { 1.0 } else { own };
                        let v = if (cur - g.0).abs() > 0.015 && k > 0.02 { (cur / k).clamp(0.0, 1.0) } else { o.0 };
                        let m = if cur_m != g.1 { cur_m } else { o.1 };
                        self.original.insert(exe.clone(), (v, m));
                        new_original = true;
                    }
                    _ => {}
                }
                let (trim, muted) = self.original.get(exe).copied().unwrap_or((1.0, false));
                // While friends listen, "silent for me" must not be true silence, or there would be
                // nothing left to send them: -60 dB cannot be heard and is brought back up later.
                let (vol, gain, mute) = if fx {
                    (trim, 1.0, muted)
                } else if own < 0.001 {
                    if share(*idx) {
                        (0.001 * trim, 1000.0, muted)
                    } else {
                        (0.0, 0.0, true)
                    }
                } else {
                    (own * trim, 1.0 / own, muted)
                };
                let mut now = cur;
                if (cur - vol).abs() > 0.0004 && !(mute && cur_m) {
                    let _ = s.vol.SetMasterVolume(vol, std::ptr::null());
                    now = vol;
                }
                self.given.insert(s.key.clone(), (now, mute));
                if cur_m != mute {
                    let _ = s.vol.SetMute(mute, std::ptr::null());
                }
                if self.captures.contains_key(&s.pid) && self.levels.get(&s.pid) != Some(&gain) {
                    self.levels.insert(s.pid, gain);
                    self.core.engine(Msg::Level { pid: s.pid, gain });
                }
            }
        }
        if new_original {
            self.save_state();
        }
    }

    fn send_params(&mut self) {
        let cfg = self.core.config();
        let voice = if cfg.voice_on { self.voice_out(&cfg).map(|d| d.id.clone()) } else { None };
        let clip = self.core.clip_running();
        let test = self.core.mic_page.load(Relaxed) && self.core.visible.load(Relaxed);
        let need_mic = voice.is_some() || cfg.monitor.on || test || (clip && cfg.clips.mic);
        let mic = if !need_mic {
            None
        } else {
            let partner = self.voice_out(&cfg).and_then(|d| cable_partner(&d.name, &self.mics)).map(|d| d.id.clone());
            self.mics
                .iter()
                .find(|d| !cfg.mic_device.is_empty() && d.id == cfg.mic_device)
                // never listen to our own cable: that would be a feedback loop
                .or_else(|| self.mics.iter().find(|d| d.default && Some(&d.id) != partner.as_ref()))
                .or_else(|| self.mics.iter().find(|d| Some(&d.id) != partner.as_ref() && !d.name.to_lowercase().contains("cable")))
                .map(|d| d.id.clone())
        };
        let hp = self.headphones(&cfg).map(|d| d.id.clone());
        let p = Params {
            mic,
            voice_out: voice.clone(),
            listen: if clip { hp.clone() } else { None },
            headphones: hp,
            mic_cfg: cfg.mic.clone(),
            monitor: cfg.monitor.on.then_some(cfg.monitor.vol),
            chans: (0..CHANNELS)
                .map(|i| {
                    let c = &cfg.channels[i];
                    let fx_live = self.fx_live(&cfg, i);
                    let out = (fx_live && !c.out.is_empty()).then(|| self.ear(&cfg, i).map(|d| d.id.clone())).flatten();
                    ChanParams { own: cfg.own_gain(&c.id), share: c.share, share_vol: c.share_vol, fx: c.fx.clone(), fx_live, out }
                })
                .collect(),
            share_on: cfg.stream.on && voice.is_some(),
            duck: cfg.stream.duck.then_some(cfg.stream.duck_amount),
            through_mute: cfg.stream.through_mute,
        };
        if self.sent.as_ref() != Some(&p) {
            self.core.engine(Msg::Params(Box::new(p.clone())));
            self.sent = Some(p);
        }
    }

    /// Decide whose sound the audio thread needs, and open or close the taps.
    fn captures(&mut self, cfg: &Config) {
        let voice = cfg.voice_on && self.voice_out(cfg).is_some();
        let mut want: HashMap<u32, usize> = HashMap::new();
        for (s, _, idx) in &self.sess {
            if *idx >= CHANNELS || s.pid == SYSTEM_PID {
                continue;
            }
            let share = voice && cfg.stream.on && cfg.channels[*idx].share;
            if share || self.fx_live(cfg, *idx) {
                want.insert(s.pid, *idx);
            }
        }
        if want.len() > 1 {
            // a tap includes the helpers a program started, so skip a helper whose parent is tapped
            let mut pids: Vec<u32> = want.keys().copied().collect();
            pids.sort_unstable();
            if self.family.0 != pids {
                let t = proc::table();
                let mut helpers = vec![];
                for pid in pids.iter().copied() {
                    let mut at = pid;
                    for _ in 0..12 {
                        let Some((parent, _)) = t.get(&at) else { break };
                        if *parent == 0 || *parent == at {
                            break;
                        }
                        at = *parent;
                        if pids.contains(&at) {
                            helpers.push(pid);
                            break;
                        }
                    }
                }
                self.family = (pids, helpers);
            }
            for h in &self.family.1 {
                want.remove(h);
            }
        }
        // a program whose sound is no longer needed is no longer a problem to report
        self.failed.retain(|p, _| want.contains_key(p));
        let gone: Vec<u32> = self.captures.keys().filter(|p| !want.contains_key(p)).copied().collect();
        for pid in gone {
            self.captures.remove(&pid);
            self.levels.remove(&pid);
            self.core.engine(Msg::Remove { pid });
        }
        for (pid, chan) in want {
            match self.captures.get(&pid) {
                Some(c) if *c == chan => {}
                Some(_) => {
                    self.captures.insert(pid, chan);
                    self.core.engine(Msg::Move { pid, chan });
                }
                None => {
                    if let Some((t, n)) = self.failed.get(&pid) {
                        if t.elapsed().as_secs() < (2u64 << (*n).min(5)) {
                            continue;
                        }
                    }
                    match audio::Capture::process(pid) {
                        Ok(cap) => {
                            self.captures.insert(pid, chan);
                            self.core.engine(Msg::Add { pid, chan, cap });
                            self.failed.remove(&pid);
                        }
                        Err(e) => {
                            let n = self.failed.get(&pid).map(|f| f.1 + 1).unwrap_or(0);
                            self.failed.insert(pid, (Instant::now(), n));
                            self.core.log(format!("tap {pid}: {e}"));
                        }
                    }
                }
            }
        }
        self.apply_levels();
    }

    fn emit_state(&mut self, cfg: &Config) {
        let hp = self.headphones(cfg).cloned();
        // --- master fader follows the headphones ---
        let id = hp.as_ref().map(|d| d.id.clone()).unwrap_or_default();
        if self.master.as_ref().map(|m| &m.0) != Some(&id) {
            self.master = audio::open_id(&self.en, &id).and_then(|d| audio::endpoint_volume(&d)).ok().map(|v| (id.clone(), v));
        }
        let (mv, mm) = self
            .master
            .as_ref()
            .map(|(_, v)| unsafe { (v.GetMasterVolumeLevelScalar().unwrap_or(1.0), v.GetMute().map(|b| b.as_bool()).unwrap_or(false)) })
            .unwrap_or((1.0, false));

        let mut apps: Vec<AppInfo> = vec![];
        for (s, exe, idx) in &self.sess {
            if let Some(a) = apps.iter_mut().find(|a| a.exe == *exe) {
                a.active |= s.active;
                continue;
            }
            let k = &self.known[&s.pid];
            apps.push(AppInfo {
                exe: exe.clone(),
                name: k.name.clone(),
                icon: k.icon.clone(),
                channel: cfg.channels.get(*idx).map(|c| c.id.clone()).unwrap_or("none".into()),
                active: s.active,
                guessed: !cfg.apps.contains_key(exe),
                vol: self.original.get(exe).map(|o| o.0).unwrap_or(1.0),
                muted: self.original.get(exe).map(|o| o.1).unwrap_or(false),
            });
        }
        apps.sort_by(|a, b| a.exe.cmp(&b.exe));
        if apps != self.last_apps {
            self.core.emit(json!({"ev": "apps", "apps": apps}));
            self.last_apps = apps;
        }

        let vo = self.voice_out(cfg).cloned();
        let mic_id = self.sent.as_ref().and_then(|s| s.mic.clone());
        let st = json!({
            "outs": self.outs, "mics": self.mics,
            "voice_out": vo, "headphones": hp, "parking": self.parking(cfg).cloned(),
            "friends_mic": vo.as_ref().and_then(|d| cable_partner(&d.name, &self.mics)).map(|d| d.name.clone()),
            "mic_id": mic_id,
            "master": mv, "master_mute": mm,
            "game": self.game, "routing_ok": self.policy.is_some(),
            "taps_failed": self.failed.keys().filter_map(|p| self.known.get(p)).map(|k| k.name.clone()).collect::<Vec<_>>(),
        });
        if st != self.last_state {
            let mut e = st.clone();
            e["ev"] = json!("system");
            self.core.emit(e.clone());
            *self.core.system.lock().unwrap() = e;
            self.last_state = st;
        }
        *self.core.apps_now.lock().unwrap() = json!(self.last_apps);
    }

    fn emit_meters(&mut self) {
        let l = &self.core.live;
        let mut pk = [0.0f32; CHANNELS];
        for (s, _, idx) in &self.sess {
            if *idx < CHANNELS {
                if let Some(m) = &s.meter {
                    pk[*idx] = pk[*idx].max(unsafe { m.GetPeakValue().unwrap_or(0.0) });
                }
            }
        }
        let on = l.running.load(Relaxed) && l.mic_ok.load(Relaxed);
        let mut m = json!({
            "ev": "m", "c": pk.map(r3),
            "mic": on,
            "i": r3(if on { get(&l.mic_in) } else { 0.0 }), "o": r3(if on { get(&l.mic_out) } else { 0.0 }),
            "f": r3(if l.voice_ok.load(Relaxed) { get(&l.friends) } else { 0.0 }),
            "v": r1(get(&l.voice)), "gr": r1(get(&l.reduction)), "gt": get(&l.gate_thr).round(),
            "go": l.gate_open.load(Relaxed), "h": l.hits.load(Relaxed), "load": r2(get(&l.load)),
            "x": l.glitches.load(Relaxed), "u": l.mic_gaps.load(Relaxed), "d": get(&l.delay).round(),
        });
        if self.core.mic_page.load(Relaxed) {
            if let Some(s) = self.core.spectrum() {
                m["s"] = json!(s);
            }
        }
        // --- the sound board and the microphone trial ---
        let playing = l.playing.lock().unwrap().clone();
        if !playing.is_empty() {
            m["pl"] = json!(playing);
        }
        let tr = l.trial.load(Relaxed);
        if tr > 0 {
            m["ta"] = json!(round(get(&l.trial_at), 100.0));
        }
        let state = json!({"ev": "trial", "state": tr, "voice": get(&l.trial_voice).round(), "room": get(&l.trial_room).round(), "peak": get(&l.trial_peak).round()});
        if state != self.last_trial {
            self.core.emit(state.clone());
            self.last_trial = state;
        }
        let text = m.to_string();
        self.still = if text == self.last_meters { self.still + 1 } else { 0 };
        // The bars in the window need about a second to sink. After that an unchanged picture is not
        // sent again, so that a quiet window does no work at all.
        if self.still < 25 {
            self.core.emit(m);
            self.last_meters = text;
        }
        // decay is done by the audio thread; when it sleeps, clear the values
        if !on {
            let z = engine::Live::default();
            l.mic_in.store(z.mic_in.load(Relaxed), Relaxed);
            l.mic_out.store(0, Relaxed);
        }
    }
}
// Numbers for the window are rounded to what can be seen there.
fn round(x: f32, steps: f64) -> f64 {
    (x as f64 * steps).round() / steps
}
fn r1(x: f32) -> f64 {
    round(x, 10.0)
}
fn r2(x: f32) -> f64 {
    round(x, 200.0)
}
fn r3(x: f32) -> f64 {
    // quieter than -60 dB does not move a meter
    if x < 0.001 { 0.0 } else { round(x, 1000.0) }
}
