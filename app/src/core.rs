//! Joins everything: settings, the audio thread, the program watcher, clips and the window.
use crate::config::{self, Config};
use crate::engine::{Live, Msg};
use crate::win::{hotkeys::Hotkeys, proc, sys};
use crate::{apps, clips, update};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use wazn_dsp::cfg::{flat_bands, Band, EqCfg};

/// What the window host has to do for us.
#[derive(Debug, Clone)]
pub enum Ui {
    Js(String),
    Show,
    Hide,
    Tray,
    Theme,
    Quit,
}

pub struct Core {
    cfg: Mutex<Arc<Config>>,
    changed: Mutex<Option<Instant>>,
    pub live: Arc<Live>,
    engine_tx: Mutex<Sender<Msg>>,
    apps_tx: Mutex<Sender<apps::Cmd>>,
    clips_tx: Mutex<Sender<clips::Cmd>>,
    update_tx: Mutex<Sender<update::Cmd>>,
    update_now: Mutex<Value>,
    ui: OnceLock<Box<dyn Fn(Ui) + Send + Sync>>,
    keys: OnceLock<Hotkeys>,
    pub visible: AtomicBool,
    /// our own window, 0 when there is none
    pub hwnd: std::sync::atomic::AtomicIsize,
    pub mic_page: AtomicBool,
    pub clip_on: AtomicBool,
    pub system: Mutex<Value>,
    pub apps_now: Mutex<Value>,
    pub clip_state: Mutex<Value>,
    busy_keys: Mutex<Vec<String>>,
    webview: Mutex<HashMap<u32, bool>>,
    log: Mutex<Vec<String>>,
    stopped: AtomicBool,
    guard_on: AtomicBool,
    down: AtomicU64,
}

pub fn presets() -> &'static Value {
    static P: OnceLock<Value> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(include_str!("presets.json")).expect("presets"))
}
/// Bands of a built-in or personal equaliser preset.
pub fn preset_eq(cfg: &Config, id: &str) -> Option<EqCfg> {
    if let Some(p) = cfg.presets.iter().find(|p| p.id == id) {
        return p.eq.clone().map(|mut e| {
            e.on = true;
            e.preset = id.into();
            e
        });
    }
    let p = presets()["eq"].as_array()?.iter().find(|p| p["id"] == id)?;
    let bands = match p["bands"].as_array() {
        Some(_) => serde_json::from_value::<Vec<Band>>(p["bands"].clone()).ok()?,
        None => flat_bands(),
    };
    Some(EqCfg { on: true, preset: id.into(), pre: p["pre"].as_f64().unwrap_or(0.0) as f32, bands })
}

/// Brings settings from an earlier version up to date.
pub fn upgrade(mut c: Config) -> Config {
    if c.version < 2 {
        // 1.1: the strong isolation is the standard, and knocks are taken out while you talk
        if c.mic.ai.on && c.mic.ai.mode == "light" {
            c.mic.ai.mode = "ultra".into();
            c.mic.ai.strength = c.mic.ai.strength.max(95.0);
        }
        if !c.mic.nr.on {
            c.mic.nr = Default::default();
        } else {
            c.mic.nr.impact = c.mic.nr.impact.max(80.0);
        }
        c.version = 2;
    }
    // a built-in preset that was chosen by name follows its newest tuning
    let look = c.clone();
    let fresh = |e: &mut EqCfg| {
        let id = if e.preset == "g_br" { "g_fps" } else { e.preset.as_str() };
        if look.presets.iter().any(|p| p.id == id) || id == "custom" {
            return;
        }
        match preset_eq(&look, id) {
            Some(n) => *e = EqCfg { on: e.on, ..n },
            None => e.preset = "custom".into(),
        }
    };
    fresh(&mut c.mic.eq);
    for ch in c.channels.iter_mut() {
        fresh(&mut ch.fx.eq);
    }
    c
}

impl Core {
    pub fn new(cfg: Config, live: Arc<Live>, e: Sender<Msg>, a: Sender<apps::Cmd>, c: Sender<clips::Cmd>, u: Sender<update::Cmd>) -> Arc<Core> {
        Arc::new(Core {
            cfg: Mutex::new(Arc::new(cfg)),
            changed: Mutex::new(None),
            live,
            engine_tx: Mutex::new(e),
            apps_tx: Mutex::new(a),
            clips_tx: Mutex::new(c),
            update_tx: Mutex::new(u),
            update_now: Mutex::new(Value::Null),
            ui: OnceLock::new(),
            keys: OnceLock::new(),
            visible: AtomicBool::new(false),
            hwnd: Default::default(),
            mic_page: AtomicBool::new(false),
            clip_on: AtomicBool::new(false),
            system: Mutex::new(json!({"ev": "system"})),
            apps_now: Mutex::new(json!([])),
            clip_state: Mutex::new(json!({"ev": "clip_state", "state": "off"})),
            busy_keys: Mutex::new(vec![]),
            webview: Mutex::new(HashMap::new()),
            log: Mutex::new(vec![]),
            stopped: AtomicBool::new(false),
            guard_on: AtomicBool::new(false),
            down: AtomicU64::new(0),
        })
    }
    pub fn attach(&self, ui: Box<dyn Fn(Ui) + Send + Sync>) {
        let _ = self.ui.set(ui);
    }
    pub fn set_keys(&self, k: Hotkeys) {
        k.update(&self.config().hotkeys);
        let _ = self.keys.set(k);
    }
    pub fn config(&self) -> Arc<Config> {
        self.cfg.lock().unwrap().clone()
    }
    pub fn engine(&self, m: Msg) {
        let _ = self.engine_tx.lock().unwrap().send(m);
    }
    pub fn apps(&self, c: apps::Cmd) {
        let _ = self.apps_tx.lock().unwrap().send(c);
    }
    pub fn clips(&self, c: clips::Cmd) {
        let _ = self.clips_tx.lock().unwrap().send(c);
    }
    fn update(&self, c: update::Cmd) {
        let _ = self.update_tx.lock().unwrap().send(c);
    }
    pub fn set_update(&self, v: Value) {
        *self.update_now.lock().unwrap() = v.clone();
        self.emit(v);
    }
    pub fn ui(&self, u: Ui) {
        if let Some(f) = self.ui.get() {
            f(u);
        }
    }
    pub fn emit(&self, v: Value) {
        if self.visible.load(Relaxed) {
            self.ui(Ui::Js(v.to_string()));
        }
    }
    pub fn log(&self, s: String) {
        let mut l = self.log.lock().unwrap();
        l.push(format!("{} {s}", sys::stamp()));
        let n = l.len();
        if n > 200 {
            l.drain(..n - 200);
        }
        // small text file for finding out what went wrong on a computer we cannot see
        let _ = std::fs::write(config::data_dir().join("log.txt"), l.join("\r\n"));
    }
    pub fn clip_running(&self) -> bool {
        self.clip_on.load(Relaxed)
    }
    pub fn clips_game(&self, g: Option<String>) {
        self.clips(clips::Cmd::Game(g));
    }
    pub fn sound(&self, c: &crate::config::Clips, good: bool) {
        if c.sound {
            sys::chime(if good { sys::Chime::Good } else { sys::Chime::Bad });
        }
    }
    pub fn owns_webview(&self, pid: u32) -> bool {
        let mut w = self.webview.lock().unwrap();
        if let Some(b) = w.get(&pid) {
            return *b;
        }
        let me = std::process::id();
        let t = proc::table();
        let (mut at, mut ours) = (pid, false);
        for _ in 0..8 {
            let Some((p, _)) = t.get(&at) else { break };
            if *p == me {
                ours = true;
                break;
            }
            at = *p;
        }
        w.insert(pid, ours);
        ours
    }

    // ---- settings ----

    pub fn maybe_save(&self) {
        let mut c = self.changed.lock().unwrap();
        if matches!(*c, Some(t) if t.elapsed() > Duration::from_millis(900)) {
            *c = None;
            drop(c);
            if let Err(e) = config::save(&self.config()) {
                self.log(format!("settings not saved: {e}"));
            }
        }
    }

    fn replace(&self, new: Config, tell_window: bool) {
        let old = self.config();
        if *old == new {
            return;
        }
        let new = Arc::new(new);
        *self.cfg.lock().unwrap() = new.clone();
        *self.changed.lock().unwrap() = Some(Instant::now());

        let routing = old.apps != new.apps
            || old.voice_out != new.voice_out
            || old.voice_on != new.voice_on
            || old.headphones != new.headphones
            || old.parking != new.parking
            || old.mic_device != new.mic_device
            || old.game_presets != new.game_presets
            || old.stream.on != new.stream.on
            || old.channels.iter().zip(&new.channels).any(|(a, b)| a.share != b.share || a.fx.on != b.fx.on || a.name != b.name);
        self.apps(if routing { apps::Cmd::Config } else { apps::Cmd::Levels });
        if old.clips != new.clips {
            self.clips(clips::Cmd::Config);
        }
        if old.hotkeys != new.hotkeys {
            if let Some(k) = self.keys.get() {
                k.update(&new.hotkeys);
            }
        }
        if (old.general.startup, old.general.start_hidden) != (new.general.startup, new.general.start_hidden) {
            sys::set_startup(new.general.startup, new.general.start_hidden);
        }
        if old.mic.mute != new.mic.mute || old.lang != new.lang || old.channels.iter().zip(&new.channels).any(|(a, b)| a.share != b.share) {
            self.ui(Ui::Tray);
        }
        if old.general.theme != new.general.theme {
            self.ui(Ui::Theme);
        }
        if tell_window {
            self.emit(json!({"ev": "config", "config": *new}));
        }
    }

    pub fn apply_game_preset(&self, id: &str) {
        let mut c = (*self.config()).clone();
        if let Some(eq) = preset_eq(&c, id) {
            if let Some(g) = c.channels.iter_mut().find(|c| c.id == "game") {
                g.fx.eq = eq;
            }
            self.replace(c, true);
        }
    }

    pub fn hotkeys_busy(&self, b: Vec<String>) {
        *self.busy_keys.lock().unwrap() = b.clone();
        self.emit(json!({"ev": "keys", "busy": b}));
    }

    /// A shortcut or a tray item.
    pub fn action(&self, a: &str) {
        let mut c = (*self.config()).clone();
        let toggle = |on: bool| sys::chime(if on { sys::Chime::On } else { sys::Chime::Off });
        match a {
            "save" => return self.clips(clips::Cmd::Save(c.clips.secs)),
            "save_short" => return self.clips(clips::Cmd::Save(c.clips.secs_short)),
            "record" => return self.clips(clips::Cmd::Record),
            "show" => return self.ui(Ui::Show),
            "mute" => {
                c.mic.mute = !c.mic.mute;
                toggle(!c.mic.mute);
            }
            "monitor" => {
                c.monitor.on = !c.monitor.on;
                toggle(c.monitor.on);
            }
            "share_game" | "share_media" => {
                let id = &a[6..];
                if let Some(ch) = c.channels.iter_mut().find(|c| c.id == id) {
                    ch.share = !ch.share;
                    toggle(ch.share);
                }
            }
            _ => return,
        }
        self.replace(c, true);
    }

    // ---- window ----

    pub fn hello(&self) -> Value {
        json!({
            "ev": "hello",
            "version": env!("CARGO_PKG_VERSION"),
            "config": *self.config(),
            "defaults": Config::default(),
            "presets": presets(),
            "system": *self.system.lock().unwrap(),
            "apps": *self.apps_now.lock().unwrap(),
            "clip": *self.clip_state.lock().unwrap(),
            "update": *self.update_now.lock().unwrap(),
            "screens": proc::screens(),
            "busy_keys": *self.busy_keys.lock().unwrap(),
            "dark": sys::apps_use_dark(),
            "clip_folder": clips::folder(&self.config().clips).to_string_lossy(),
            "tool": clips::tool().exists(),
            "cores": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4),
        })
    }

    /// One message from the window.
    pub fn handle(self: &Arc<Self>, text: &str) {
        let Ok(m) = serde_json::from_str::<Value>(text) else { return };
        let s = |k: &str| m[k].as_str().unwrap_or("").to_string();
        let clips_cfg = || self.config().clips.clone();
        match m["cmd"].as_str().unwrap_or("") {
            "hello" => {
                self.visible.store(true, Relaxed);
                self.emit(self.hello());
                self.apps(apps::Cmd::Config);
                self.update(update::Cmd::Look);
            }
            "update" => self.update(update::Cmd::Install),
            "update_ask" => self.update(update::Cmd::Ask),
            "set" => match config::set_path(&self.config(), &s("path"), m["value"].clone()) {
                Ok(c) => self.replace(c, false),
                Err(e) => {
                    self.log(format!("set {}: {e}", s("path")));
                    self.emit(json!({"ev": "config", "config": *self.config()}));
                }
            },
            "master" => self.apps(apps::Cmd::Master { vol: m["vol"].as_f64().map(|v| v as f32), mute: m["mute"].as_bool() }),
            "app" => self.apps(apps::Cmd::App { exe: s("exe"), vol: m["vol"].as_f64().map(|v| v as f32), mute: m["mute"].as_bool() }),
            "page" => {
                let mic = s("name") == "mic";
                self.mic_page.store(mic, Relaxed);
                self.live.want_wave.store(mic, Relaxed);
                self.apps(apps::Cmd::Levels);
                if s("name") == "clips" {
                    self.clips(clips::Cmd::List);
                }
            }
            "action" => self.action(&s("name")),
            "reset_routing" => {
                self.apps(apps::Cmd::ResetRouting);
                self.emit(json!({"ev": "toast", "text": "routing_reset"}));
            }
            "reset_all" => {
                let mut c = Config::default();
                c.lang = self.config().lang.clone();
                c.welcomed = true;
                self.replace(c, true);
            }
            "keys_pause" => {
                if let Some(k) = self.keys.get() {
                    k.pause();
                }
            }
            "keys_resume" => {
                if let Some(k) = self.keys.get() {
                    k.update(&self.config().hotkeys);
                }
            }
            "open" => {
                // fixed places only; the window can never ask for an arbitrary address
                match s("what").as_str() {
                    "vbcable" => sys::open("https://vb-audio.com/Cable/"),
                    "hifi" => sys::open("https://vb-audio.com/Cable/index.htm#DownloadASIOBridge"),
                    "sound" => sys::open("ms-settings:sound"),
                    "sound_apps" => sys::open("ms-settings:apps-volume"),
                    "mic_privacy" => sys::open("ms-settings:privacy-microphone"),
                    "releases" => sys::open("https://github.com/jasoom-299/Wazn/releases"),
                    "log" => sys::open(&config::data_dir().to_string_lossy()),
                    _ => {}
                }
            }
            "clip_save" => self.clips(clips::Cmd::Save(m["secs"].as_u64().unwrap_or(30) as u32)),
            "clip_record" => self.clips(clips::Cmd::Record),
            "clip_list" => self.clips(clips::Cmd::List),
            "clip_probe" => self.clips(clips::Cmd::Probe),
            "clip_trim" => self.clips(clips::Cmd::Trim { name: s("name"), from: m["from"].as_f64().unwrap_or(0.0), to: m["to"].as_f64().unwrap_or(0.0) }),
            "clip_shrink" => self.clips(clips::Cmd::Shrink { name: s("name"), mb: m["mb"].as_u64().unwrap_or(10) as u32 }),
            "clip_open" => {
                if let Some(p) = clips::clip_path(&clips_cfg(), &s("name")) {
                    sys::open(&p.to_string_lossy());
                }
            }
            "clip_reveal" => {
                if let Some(p) = clips::clip_path(&clips_cfg(), &s("name")) {
                    sys::reveal(&p);
                }
            }
            "clip_copy" => {
                if let Some(p) = clips::clip_path(&clips_cfg(), &s("name")) {
                    let ok = sys::copy_file(&p);
                    self.emit(json!({"ev": "toast", "text": if ok { "copied" } else { "copy_failed" }}));
                }
            }
            "clip_delete" => {
                if let Some(p) = clips::clip_path(&clips_cfg(), &s("name")) {
                    let ok = sys::recycle(&p);
                    self.emit(json!({"ev": "toast", "text": if ok { "deleted" } else { "delete_failed" }}));
                    self.clips(clips::Cmd::List);
                }
            }
            "clip_rename" => {
                if let Some(p) = clips::clip_path(&clips_cfg(), &s("name")) {
                    let to: String = s("to").chars().filter(|c| !"\\/:*?\"<>|".contains(*c) && !c.is_control()).collect();
                    let to = to.trim().trim_end_matches('.').to_string();
                    let q = p.with_file_name(format!("{to}.mp4"));
                    if !to.is_empty() && !q.exists() && std::fs::rename(&p, &q).is_ok() {
                        let _ = std::fs::rename(clips::thumb_path(&s("name")), clips::thumb_path(&format!("{to}.mp4")));
                    } else if p != q {
                        self.emit(json!({"ev": "toast", "text": "rename_failed"}));
                    }
                    self.clips(clips::Cmd::List);
                }
            }
            "clip_folder_open" => {
                let f = clips::folder(&clips_cfg());
                let _ = std::fs::create_dir_all(&f);
                sys::open(&f.to_string_lossy());
            }
            "clip_folder_pick" => {
                let me = self.clone();
                std::thread::spawn(move || {
                    if let Some(f) = sys::pick_folder() {
                        let mut c = (*me.config()).clone();
                        c.clips.folder = f;
                        me.replace(c, true);
                        me.clips(clips::Cmd::List);
                    }
                });
            }
            "export" => {
                let me = self.clone();
                std::thread::spawn(move || {
                    if let Some(f) = sys::pick_file(true) {
                        let ok = serde_json::to_vec_pretty(&*me.config()).ok().and_then(|b| std::fs::write(f, b).ok()).is_some();
                        me.emit(json!({"ev": "toast", "text": if ok { "exported" } else { "export_failed" }}));
                    }
                });
            }
            "import" => {
                let me = self.clone();
                std::thread::spawn(move || {
                    if let Some(f) = sys::pick_file(false) {
                        match std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<Config>(&b).ok()) {
                            Some(mut c) => {
                                c.sanitize();
                                let mut c = upgrade(c);
                                c.welcomed = true;
                                me.replace(c, true);
                                me.emit(json!({"ev": "toast", "text": "imported"}));
                            }
                            None => me.emit(json!({"ev": "toast", "text": "import_failed"})),
                        }
                    }
                });
            }
            "log" => self.log(format!("window: {}", s("text").chars().take(400).collect::<String>())),
            "hide" => self.ui(Ui::Hide),
            "quit" => self.ui(Ui::Quit),
            _ => {}
        }
    }

    /// Voice spectrum for the equaliser picture: 48 bars, 0..1.
    pub fn spectrum(&self) -> Option<Vec<f32>> {
        let w = {
            let g = self.live.wave.lock().unwrap();
            if g.len() < 2048 {
                return None;
            }
            g[g.len() - 2048..].to_vec()
        };
        Some(crate::spectrum::bars(&w))
    }

    // ---- life and death ----

    /// While programs are parked on the silent output, a tiny second copy of us waits. If we crash,
    /// it gives those programs their sound back.
    pub fn guard(&self, needed: bool) {
        if needed && !self.guard_on.swap(true, Relaxed) {
            if let Ok(exe) = std::env::current_exe() {
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new(exe).arg("--guard").arg(std::process::id().to_string()).creation_flags(0x0800_0000).spawn();
            }
        }
    }

    pub fn shutdown(&self) {
        if self.stopped.swap(true, Relaxed) {
            return;
        }
        self.down.store(1, Relaxed);
        let _ = config::save(&self.config());
        let (tx, rx) = std::sync::mpsc::channel();
        self.apps(apps::Cmd::Quit(tx.clone()));
        self.clips(clips::Cmd::Quit(tx));
        for _ in 0..2 {
            let _ = rx.recv_timeout(Duration::from_millis(2500));
        }
        self.engine(Msg::Quit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_preset_is_usable() {
        let c = Config::default();
        let p = presets();
        let mut seen = std::collections::HashSet::new();
        for e in p["eq"].as_array().unwrap() {
            let id = e["id"].as_str().unwrap();
            assert!(seen.insert(id.to_string()), "{id} twice");
            assert_eq!(preset_eq(&c, id).unwrap().bands.len(), 10, "{id}");
        }
        for m in p["mic"].as_array().unwrap() {
            assert!(preset_eq(&c, m["eq"].as_str().unwrap()).is_some());
            let _: wazn_dsp::cfg::AiCfg = serde_json::from_value(m["ai"].clone()).unwrap();
        }
    }
    #[test]
    fn settings_from_1_0_get_the_improvements() {
        let mut old: Config = serde_json::from_str(r#"{"version":1,"mic":{"gain":4,"ai":{"on":true,"mode":"light","strength":90},"nr":{"on":false,"background":50,"impact":50},"eq":{"on":true,"preset":"m_clear","bands":[]}}}"#).unwrap();
        old.sanitize();
        let c = upgrade(old);
        assert_eq!((c.mic.gain, c.mic.ai.mode.as_str(), c.mic.nr.on, c.mic.nr.impact, c.mic.nr.background), (4.0, "ultra", true, 80.0, 0.0));
        assert_eq!(c.mic.eq.bands.len(), 10);
        // what the person set by hand stays
        let mut mine: Config = serde_json::from_str(r#"{"version":1,"mic":{"ai":{"on":false},"eq":{"on":true,"preset":"custom","bands":[{"freq":500,"gain":3}]}}}"#).unwrap();
        mine.sanitize();
        let c = upgrade(mine);
        assert!(!c.mic.ai.on && c.mic.eq.bands.len() == 1 && c.version == 2);
        assert_eq!(upgrade(c.clone()), c);
    }
}
