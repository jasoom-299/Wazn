//! Keeps the last seconds of the screen in memory and turns them into a video on a key press.
//! The picture never leaves the graphics card until it is encoded; ffmpeg does that part as a
//! separate small program (wazn-clip.exe), so a problem there can never stop the sound.
use crate::config::Clips;
use crate::core::Core;
use crate::engine::Msg;
use crate::win::note::Mark;
use crate::win::proc::Screen;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wazn_dsp::replay::ReplayBuffer;

pub enum Cmd {
    Config,
    Game(Option<String>),
    Save(u32),
    Record,
    Probe,
    List,
    Trim { name: String, from: f64, to: f64 },
    Shrink { name: String, mb: u32 },
    Quit(std::sync::mpsc::Sender<()>),
}

/// One way of capturing and encoding.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Route {
    /// gpu: frames stay on the card; copy: read back to memory; gdi: old screen copy
    pub grab: String,
    pub enc: String,
}

pub fn routes(c: &Clips, s: &Screen) -> Vec<Route> {
    let codec = if c.codec == "hevc" { "hevc" } else { "h264" };
    let fam = |f: &str| format!("{codec}_{f}");
    let mut out = vec![];
    let mut add = |g: &str, e: String| out.push(Route { grab: g.into(), enc: e });
    let auto = match s.gpu.as_str() {
        "nvidia" => "nvenc",
        "amd" => "amf",
        "intel" => "qsv",
        _ => "",
    };
    let pick = if c.encoder == "auto" { auto } else { c.encoder.as_str() };
    if !pick.is_empty() && pick != "cpu" {
        add("gpu", fam(pick));
        add("copy", fam(pick));
    }
    if c.encoder == "auto" {
        // laptops: the screen hangs on one card, the encoder may sit on the other
        for f in ["nvenc", "amf", "qsv"] {
            if f != pick {
                add("copy", fam(f));
            }
        }
    }
    add("copy", "libx264".into());
    add("gdi", "libx264".into());
    out
}

fn even(x: u32) -> u32 {
    x & !1
}
pub fn out_size(c: &Clips, s: &Screen) -> (u32, u32) {
    if c.height == 0 || c.height >= s.h {
        return (even(s.w), even(s.h));
    }
    (even((s.w as f64 * c.height as f64 / s.h as f64).round() as u32), even(c.height))
}

/// Full argument list for the capture program.
/// `t0`: wall clock second that both picture and sound count from.
pub fn args(c: &Clips, s: &Screen, r: &Route, t0: f64, probe: bool) -> Vec<String> {
    let mut a: Vec<String> = vec![];
    macro_rules! p { ($($x:expr),+ $(,)?) => {{ $( a.push($x.to_string()); )+ }} }
    p!("-hide_banner", "-loglevel", "warning", "-nostats");
    let (w, h) = out_size(c, s);
    let scaled = (w, h) != (even(s.w), even(s.h));
    let align = format!("setpts='st(0,if(eq(N,0),time(0)-{t0:.3},ld(0)))*0+PTS+ld(0)/TB'");
    let mouse = c.cursor as u32;
    let mut v = String::new();
    if r.grab == "gdi" {
        p!("-f", "gdigrab", "-framerate", c.fps.min(60), "-draw_mouse", mouse, "-i", "desktop");
        v += "[0:v]setpts=PTS-STARTPTS,";
        v += &align;
        v += &format!(",scale={w}:{h}:flags=fast_bilinear,format=yuv420p");
    } else {
        p!("-init_hw_device", format!("d3d11va=dx:{}", s.adapter), "-filter_hw_device", "dx");
        v += &format!("ddagrab=output_idx={}:framerate={}:draw_mouse={mouse},{align}", s.output, c.fps);
        if r.grab == "gpu" {
            if r.enc.ends_with("_qsv") {
                v += &format!(",scale_d3d11=width={w}:height={h}:format=nv12,hwmap=derive_device=qsv,format=qsv");
            } else if scaled || (even(s.w), even(s.h)) != (s.w, s.h) {
                v += &format!(",scale_d3d11=width={w}:height={h}:format=nv12");
            }
        } else {
            if scaled {
                // shrink on the card first, so less has to be read back
                v += &format!(",scale_d3d11=width={w}:height={h}:format=nv12,hwdownload,format=nv12");
            } else {
                v += &format!(",hwdownload,format=bgra,scale={w}:{h}:flags=fast_bilinear");
            }
            v += if r.enc == "libx264" { ",format=yuv420p" } else { ",format=nv12" };
        }
    }
    v += "[v]";
    let audio = !probe;
    let ai = if r.grab == "gdi" { 1 } else { 0 };
    let mut maps = vec!["[v]"];
    if audio {
        p!("-f", "f32le", "-ar", "48000", "-ac", "4", "-i", "pipe:0");
        if c.mic && c.separate {
            v += &format!(";[{ai}:a]asplit=3[a0][a1][a2];[a0]pan=stereo|c0=c0+c2|c1=c1+c3[am];[a1]pan=stereo|c0=c0|c1=c1[ap];[a2]pan=stereo|c0=c2|c1=c3[ac]");
            maps.extend(["[am]", "[ap]", "[ac]"]);
        } else if c.mic {
            v += &format!(";[{ai}:a]pan=stereo|c0=c0+c2|c1=c1+c3[am]");
            maps.push("[am]");
        } else {
            v += &format!(";[{ai}:a]pan=stereo|c0=c0|c1=c1[am]");
            maps.push("[am]");
        }
    }
    p!("-filter_complex", v);
    for m in maps {
        p!("-map", m);
    }
    let b = c.bitrate(s.h);
    let fps = if r.grab == "gdi" { c.fps.min(60) } else { c.fps };
    p!("-c:v", r.enc, "-b:v", format!("{:.0}k", b * 1000.0), "-maxrate", format!("{:.0}k", b * 1500.0), "-bufsize", format!("{:.0}k", b * 2000.0), "-g", fps);
    match r.enc.split('_').nth(1).unwrap_or("x264") {
        "nvenc" => p!("-preset", "p4", "-tune", "hq", "-rc", "vbr", "-spatial-aq", "1", "-forced-idr", "1"),
        "amf" => {
            p!("-usage", "transcoding", "-quality", "balanced", "-rc", "vbr_peak");
            // stream headers in front of every key frame, so a clip can start at any of them
            if r.enc.starts_with("hevc") {
                p!("-header_insertion_mode", "idr");
            } else {
                p!("-header_spacing", fps);
            }
        }
        "qsv" => p!("-preset", "faster"),
        _ => p!("-preset", "superfast", "-tune", "zerolatency", "-threads", cpu_threads()),
    }
    if audio {
        p!("-c:a", "aac", "-b:a", "192k");
    }
    if probe {
        p!("-frames:v", "12", "-f", "null", "-");
    } else {
        p!("-fps_mode", "passthrough", "-muxdelay", "0", "-muxpreload", "0", "-flush_packets", "1", "-f", "mpegts", "pipe:1");
    }
    a
}
fn cpu_threads() -> usize {
    (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) / 3).clamp(1, 6)
}

pub fn tool() -> PathBuf {
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default();
    for n in ["wazn-clip.exe", "ffmpeg.exe"] {
        if dir.join(n).exists() {
            return dir.join(n);
        }
    }
    "ffmpeg.exe".into()
}
fn command() -> Command {
    let mut c = Command::new(tool());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c
}
fn command_low() -> Command {
    let mut c = Command::new(tool());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000 | 0x0000_4000); // and below-normal priority: the game goes first
    }
    c
}
pub fn wall() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}
fn run_quiet(mut c: Command, limit: Duration) -> Result<String, String> {
    let mut ch = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut err = ch.stderr.take().unwrap();
    let t = std::thread::spawn(move || {
        let mut s = vec![];
        let _ = err.read_to_end(&mut s);
        String::from_utf8_lossy(&s).to_string()
    });
    let t0 = Instant::now();
    loop {
        match ch.try_wait() {
            Ok(Some(st)) => {
                let s = t.join().unwrap_or_default();
                return if st.success() { Ok(s) } else { Err(tail(&s)) };
            }
            Ok(None) if t0.elapsed() > limit => {
                let _ = ch.kill();
                let _ = ch.wait();
                return Err("timeout".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(e) => return Err(e.to_string()),
        }
    }
}
/// The sound of any file as 48 kHz stereo, 32-bit float, at most `secs` long.
pub fn decode(src: &Path, secs: f32) -> Result<Vec<u8>, String> {
    let mut c = command_low();
    c.args(["-hide_banner", "-loglevel", "error", "-i"]).arg(src);
    c.args(["-map", "0:a:0", "-vn", "-t", &format!("{secs:.1}"), "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"]);
    let o = c.stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if o.stdout.is_empty() {
        return Err(tail(&String::from_utf8_lossy(&o.stderr)));
    }
    Ok(o.stdout)
}
fn tail(s: &str) -> String {
    let l: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    l[l.len().saturating_sub(4)..].join("\n")
}

struct Shared {
    buf: Mutex<ReplayBuffer>,
    rec: Mutex<Option<(std::fs::File, PathBuf, Instant)>>,
    dead: AtomicBool,
    log: Mutex<Vec<String>>,
}
struct Running {
    child: Child,
    sh: Arc<Shared>,
    born: Instant,
    key: String,
}

pub struct Clipper {
    core: Arc<Core>,
    run: Option<Running>,
    game: Option<String>,
    game_left: Option<Instant>,
    route: Option<(String, Route)>,
    fails: u32,
    retry_at: Instant,
    recording: bool,
    clock: Instant,
    state: Value,
    meta: BTreeMap<String, Meta>,
    checked: Option<Instant>,
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Meta {
    size: u64,
    secs: f64,
    w: u32,
    h: u32,
    game: String,
}

fn cache_dir() -> PathBuf {
    let d = crate::config::data_dir().join("clips");
    let _ = std::fs::create_dir_all(&d);
    d
}
pub fn thumb_path(name: &str) -> PathBuf {
    cache_dir().join(format!("{name}.jpg"))
}
pub fn folder(c: &Clips) -> PathBuf {
    if !c.folder.is_empty() {
        return PathBuf::from(&c.folder);
    }
    crate::win::sys::videos_dir().join("Wazn")
}
/// A clip by name, only if it really is a file directly inside the clip folder.
pub fn clip_path(c: &Clips, name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.contains("..") || !name.to_lowercase().ends_with(".mp4") {
        return None;
    }
    let p = folder(c).join(name);
    p.is_file().then_some(p)
}

impl Clipper {
    pub fn new(core: Arc<Core>) -> Clipper {
        let route = std::fs::read(cache_dir().join("route.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let meta = std::fs::read(cache_dir().join("index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Clipper { core, run: None, game: None, game_left: None, route, fails: 0, retry_at: Instant::now(), recording: false, clock: Instant::now(), state: Value::Null, meta, checked: None }
    }

    /// A recording that was cut off by a crash or a power failure is still there, only unfinished.
    fn rescue(&self) {
        let dir = folder(&self.core.config().clips);
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            // ".Game 2026-12-26 08-41-12.ts", the name record() gives
            let Some(name) = n.strip_prefix('.').and_then(|n| n.strip_suffix(".ts")) else { continue };
            let big = e.metadata().map(|m| m.len() > 200_000).unwrap_or(false);
            if game_of(&format!("{name}.mp4")).is_empty() {
                continue;
            }
            if big {
                self.core.log(format!("unfinished recording found: {n}"));
                let (core, dir, name) = (self.core.clone(), dir.clone(), name.to_string());
                std::thread::spawn(move || finish(&core, Ok(()), &e.path(), &dir, &name, "recorded"));
            } else {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    pub fn run(mut self, rx: Receiver<Cmd>) {
        self.rescue();
        loop {
            match rx.recv_timeout(Duration::from_millis(if self.run.is_some() || self.recording { 500 } else { 1500 })) {
                Ok(c) => match c {
                    Cmd::Config => {
                        self.checked = None;
                        self.fails = 0;
                        self.retry_at = Instant::now();
                    }
                    Cmd::Game(g) => {
                        if g.is_none() && self.game.is_some() {
                            self.game_left = Some(Instant::now());
                        } else if g.is_some() {
                            self.game_left = None;
                            self.game = g;
                        }
                    }
                    Cmd::Save(secs) => self.save(secs),
                    Cmd::Record => self.record(),
                    Cmd::Probe => {
                        self.route = None;
                        self.stop();
                        self.fails = 0;
                        self.retry_at = Instant::now();
                        self.probe_now();
                    }
                    Cmd::List => self.list(),
                    Cmd::Trim { name, from, to } => self.trim(name, from, to),
                    Cmd::Shrink { name, mb } => self.shrink(name, mb),
                    Cmd::Quit(tx) => {
                        if self.recording {
                            self.record();
                        }
                        self.stop();
                        let _ = tx.send(());
                        return;
                    }
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(_) => return,
            }
            self.supervise();
        }
    }

    fn key(c: &Clips, s: &Screen) -> String {
        format!("{}|{}|{}|{}|{}|{:?}", c.codec, c.encoder, c.height, c.fps, c.monitor, (s.adapter, s.output, s.w, s.h, &s.gpu_name))
    }
    fn full_key(c: &Clips, s: &Screen) -> String {
        format!("{}|{}|{}|{}|{}|{}", Self::key(c, s), c.quality, c.mbps, c.cursor, c.mic, c.separate)
    }
    fn screen(c: &Clips) -> Option<Screen> {
        let v = crate::win::proc::screens();
        if v.is_empty() {
            // no graphics driver information: let the old screen copy try
            return Some(Screen { adapter: 0, output: 0, w: 1920, h: 1080, hz: 60, main: true, gpu: "other".into(), gpu_name: String::new() });
        }
        v.get(c.monitor as usize).or_else(|| v.iter().find(|s| s.main)).or(v.first()).cloned()
    }

    fn supervise(&mut self) {
        let cfg = self.core.config().clips.clone();
        // keep the pictures for a little while after the game closes, the best moment is often the last
        if matches!(self.game_left, Some(t) if t.elapsed().as_secs() > 45) {
            self.game = None;
            self.game_left = None;
        }
        let want = self.recording || (cfg.on && (cfg.when == "always" || self.game.is_some()));
        if let Some(r) = &self.run {
            let dead = r.sh.dead.load(Relaxed);
            // asking the graphics driver about its screens is slow: now and then is enough
            let changed = self.checked.map(|t| t.elapsed().as_secs() >= 10).unwrap_or(true) && {
                self.checked = Some(Instant::now());
                Self::screen(&cfg).map(|s| Self::full_key(&cfg, &s) != r.key).unwrap_or(false)
            };
            if dead {
                let long = r.born.elapsed().as_secs() > 20;
                let msg = tail(&r.sh.log.lock().unwrap().join("\n"));
                self.core.log(format!("clip encoder stopped: {msg}"));
                if self.recording {
                    self.record();
                }
                self.stop();
                self.fails = if long { 1 } else { self.fails + 1 };
                if self.fails >= 3 {
                    self.route = None; // what worked before no longer does: look again
                }
                self.retry_at = Instant::now() + Duration::from_secs((2u64 << self.fails.min(5)).min(60));
            } else if !want || (changed && !self.recording) {
                self.stop();
            }
        }
        if want && self.run.is_none() && Instant::now() >= self.retry_at {
            self.start(&cfg);
        }
        self.emit(&cfg, want);
    }

    fn find_route(&mut self, cfg: &Clips, s: &Screen) -> Result<Route, String> {
        let key = Self::key(cfg, s);
        if let Some((k, r)) = &self.route {
            if *k == key {
                return Ok(r.clone());
            }
        }
        if run_quiet({ let mut c = command(); c.arg("-version"); c }, Duration::from_secs(8)).is_err() {
            return Err("missing".into());
        }
        self.core.emit(json!({"ev": "clip_state", "state": "testing"}));
        let mut why = String::new();
        for r in routes(cfg, s) {
            let mut c = command();
            c.args(args(cfg, s, &r, wall(), true));
            match run_quiet(c, Duration::from_secs(12)) {
                Ok(_) => {
                    let v = (key, r.clone());
                    let _ = std::fs::write(cache_dir().join("route.json"), serde_json::to_vec(&v).unwrap_or_default());
                    self.route = Some(v);
                    return Ok(r);
                }
                Err(e) => {
                    self.core.log(format!("capture test {}/{}: {e}", r.grab, r.enc));
                    why = e;
                }
            }
        }
        Err(why)
    }
    fn probe_now(&mut self) {
        let cfg = self.core.config().clips.clone();
        if let Some(s) = Self::screen(&cfg) {
            let r = self.find_route(&cfg, &s);
            let (ok, what) = match &r {
                Ok(r) => (true, json!(r)),
                Err(e) => (false, json!(e)),
            };
            self.core.emit(json!({"ev": "clip_probe", "ok": ok, "route": what}));
        }
        self.state = Value::Null;
    }

    fn start(&mut self, cfg: &Clips) {
        let Some(s) = Self::screen(cfg) else { return };
        let route = match self.find_route(cfg, &s) {
            Ok(r) => r,
            Err(e) => {
                self.fails += 1;
                self.retry_at = Instant::now() + Duration::from_secs(60);
                self.recording = false;
                self.core.emit(json!({"ev": "clip_error", "what": if e == "missing" { "missing" } else { "encoder" }, "detail": e}));
                return;
            }
        };
        let t0 = wall();
        let mut c = command();
        c.args(args(cfg, &s, &route, t0, false));
        let Ok(mut child) = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() else {
            self.retry_at = Instant::now() + Duration::from_secs(20);
            return;
        };
        crate::win::sys::die_with_us(&child);
        let secs = cfg.secs.max(cfg.secs_short) as f64;
        let sh = Arc::new(Shared { buf: Mutex::new(ReplayBuffer::new(secs)), rec: Mutex::new(None), dead: AtomicBool::new(false), log: Mutex::new(vec![]) });

        // sound -> encoder
        let mut stdin = child.stdin.take().unwrap();
        let (tx, arx) = sync_channel::<Vec<f32>>(200);
        std::thread::spawn(move || {
            // The sound travelled about 25 ms through buffers before it reached us.
            const LATE: f64 = 0.025;
            let mut sent: i64 = 0;
            let mut bytes: Vec<u8> = Vec::with_capacity(480 * 16);
            while let Ok(b) = arx.recv() {
                let frames = (b.len() / 4) as i64;
                let should = ((wall() - t0 - LATE) * 48_000.0) as i64;
                // After a stall some sound is missing: fill the hole so picture and sound stay together
                let missing = should - (sent + frames);
                if missing > 4800 || sent == 0 && missing > 0 {
                    let z = vec![0u8; (missing.min(48_000 * 30) * 16) as usize];
                    if stdin.write_all(&z).is_err() {
                        return;
                    }
                    sent += missing;
                } else if missing < -9600 {
                    continue;
                }
                bytes.clear();
                for v in &b {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
                if stdin.write_all(&bytes).is_err() {
                    return;
                }
                sent += frames;
            }
        });
        // encoder -> memory
        let mut out = child.stdout.take().unwrap();
        let (s2, clock) = (sh.clone(), self.clock);
        std::thread::spawn(move || {
            let mut b = vec![0u8; 256 * 1024];
            loop {
                match out.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let now = clock.elapsed().as_secs_f64();
                        // same lock order as record(): file first, then memory
                        let mut rec = s2.rec.lock().unwrap();
                        s2.buf.lock().unwrap().feed(&b[..n], now);
                        if let Some((f, _, _)) = rec.as_mut() {
                            let _ = f.write_all(&b[..n]);
                        }
                    }
                }
            }
            s2.dead.store(true, Relaxed);
        });
        let err = child.stderr.take().unwrap();
        let s3 = sh.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(err).lines().map_while(Result::ok) {
                let mut g = s3.log.lock().unwrap();
                g.push(l);
                let n = g.len();
                if n > 40 {
                    g.drain(..n - 40);
                }
            }
        });
        self.core.clip_on.store(true, Relaxed);
        self.core.engine(Msg::ClipSink(Some(tx)));
        self.core.apps(crate::apps::Cmd::Config);
        self.run = Some(Running { child, sh, born: Instant::now(), key: Self::full_key(cfg, &s) });
    }

    fn stop(&mut self) {
        if let Some(mut r) = self.run.take() {
            self.core.engine(Msg::ClipSink(None));
            self.core.clip_on.store(false, Relaxed);
            self.core.apps(crate::apps::Cmd::Config);
            let t = Instant::now();
            // closing its sound input ends it cleanly; do not wait forever
            while t.elapsed().as_millis() < 700 && matches!(r.child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = r.child.kill();
            let _ = r.child.wait();
        }
    }

    fn new_name(&self) -> String {
        let g: String = self.game.clone().unwrap_or_else(|| "Desktop".into());
        let g: String = g.chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { ' ' }).collect();
        let g = g.split_whitespace().collect::<Vec<_>>().join(" ");
        format!("{} {}", if g.is_empty() { "Clip" } else { g.trim_end_matches('.') }, crate::win::sys::stamp())
    }

    fn save(&mut self, secs: u32) {
        let cfg = self.core.config().clips.clone();
        let Some(r) = &self.run else {
            let what = if !cfg.on { "off" } else if cfg.when == "always" || self.game.is_some() { "early" } else { "waiting" };
            self.core.emit(json!({"ev": "clip_error", "what": what}));
            self.core.sound(&cfg, false);
            match what {
                "off" => self.core.say("التسييف مطفي", "Clip saving is off", Mark::Bad),
                "early" => self.core.say("توّه بادي، انتظر شوي", "Just started, wait a moment", Mark::Bad),
                _ => self.core.say("ما فيه لعبة شغّالة", "No game is running", Mark::Bad),
            }
            return;
        };
        let now = self.clock.elapsed().as_secs_f64();
        let (got, parts) = r.sh.buf.lock().unwrap().snapshot(secs as f64, now);
        if parts.is_empty() || got < 0.5 {
            self.core.emit(json!({"ev": "clip_error", "what": "early"}));
            self.core.sound(&cfg, false);
            self.core.say("توّه بادي، انتظر شوي", "Just started, wait a moment", Mark::Bad);
            return;
        }
        self.core.sound(&cfg, true);
        let n = got.round() as u32;
        let (m, k) = (n / 60, n % 60);
        self.core.say(&format!("انحفظت اللقطة  {m}:{k:02}"), &format!("Clip saved  {m}:{k:02}"), Mark::Good);
        let name = self.new_name();
        let dir = folder(&cfg);
        let core = self.core.clone();
        std::thread::spawn(move || {
            let tmp = cache_dir().join(format!("{name}.ts"));
            let ok = (|| -> std::io::Result<()> {
                std::fs::create_dir_all(&dir)?;
                let mut f = std::fs::File::create(&tmp)?;
                for p in &parts {
                    f.write_all(p)?;
                }
                f.flush()
            })();
            drop(parts);
            finish(&core, ok.map_err(|e| e.to_string()), &tmp, &dir, &name, "saved");
        });
    }

    fn record(&mut self) {
        if self.recording {
            self.recording = false;
            if let Some(r) = &self.run {
                if let Some((f, tmp, _)) = r.sh.rec.lock().unwrap().take() {
                    drop(f);
                    let cfg = self.core.config().clips.clone();
                    let (dir, name, core) = (folder(&cfg), self.new_name(), self.core.clone());
                    let _ = std::fs::create_dir_all(&dir);
                    self.core.sound(&cfg, true);
                    self.core.say("وقف التسجيل وانحفظ", "Recording saved", Mark::Good);
                    std::thread::spawn(move || finish(&core, Ok(()), &tmp, &dir, &name, "recorded"));
                }
            }
            return;
        }
        let cfg = self.core.config().clips.clone();
        self.recording = true;
        if self.run.is_none() {
            self.start(&cfg);
        }
        let Some(r) = &self.run else {
            self.recording = false;
            return;
        };
        let dir = folder(&cfg);
        let _ = std::fs::create_dir_all(&dir);
        // long recordings go next to the clips, not into the profile drive
        let tmp = dir.join(format!(".{}.ts", self.new_name()));
        match std::fs::File::create(&tmp) {
            Ok(mut f) => {
                let mut rec = r.sh.rec.lock().unwrap();
                let b = r.sh.buf.lock().unwrap();
                if b.started() {
                    for p in b.snapshot(0.0, self.clock.elapsed().as_secs_f64()).1 {
                        let _ = f.write_all(&p);
                    }
                }
                let _ = f.write_all(b.unfinished());
                *rec = Some((f, tmp, Instant::now()));
                self.core.sound(&cfg, true);
                self.core.say("بدا التسجيل", "Recording", Mark::Bad);
            }
            Err(e) => {
                self.recording = false;
                self.core.emit(json!({"ev": "clip_error", "what": "folder", "detail": e.to_string()}));
            }
        }
    }

    fn emit(&mut self, cfg: &Clips, want: bool) {
        let (mut mem, mut have, mut rec) = (0, 0.0, 0);
        if let Some(r) = &self.run {
            let b = r.sh.buf.lock().unwrap();
            mem = b.bytes();
            have = b.seconds(self.clock.elapsed().as_secs_f64()).min(cfg.secs as f64);
            drop(b);
            rec = r.sh.rec.lock().unwrap().as_ref().map(|x| x.2.elapsed().as_secs()).unwrap_or(0);
        }
        let st = json!({
            "ev": "clip_state",
            "state": if self.run.is_some() { "on" } else if want { "starting" } else if cfg.on { "waiting" } else { "off" },
            "mb": mem / 1_000_000, "secs": have as u32, "recording": self.recording, "rec_secs": rec,
            "game": self.game, "route": self.route.as_ref().map(|r| r.1.clone()),
        });
        if st != self.state {
            if self.core.visible.load(Relaxed) {
                self.core.emit(st.clone());
            }
            *self.core.clip_state.lock().unwrap() = st.clone();
            self.state = st;
        }
    }

    fn list(&mut self) {
        let cfg = self.core.config().clips.clone();
        let dir = folder(&cfg);
        let mut items = vec![];
        let mut fresh = vec![];
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.to_lowercase().ends_with(".mp4") {
                    continue;
                }
                let Ok(m) = e.metadata() else { continue };
                let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
                items.push((name, m.len(), t));
            }
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.2));
        for (n, size, _) in items.iter().take(400) {
            if self.meta.get(n).map(|m| m.size != *size).unwrap_or(true) || !thumb_path(n).exists() {
                fresh.push((n.clone(), *size));
            }
        }
        let budget = Instant::now();
        for (n, size) in fresh {
            // a big old folder is indexed over several visits instead of blocking this one
            if budget.elapsed().as_secs() > 6 {
                break;
            }
            let mut m = inspect(&dir.join(&n), &thumb_path(&n));
            m.size = size;
            m.game = self.meta.get(&n).map(|o| o.game.clone()).filter(|g| !g.is_empty()).unwrap_or_else(|| game_of(&n));
            self.meta.insert(n, m);
        }
        let names: std::collections::HashSet<&String> = items.iter().map(|i| &i.0).collect();
        let old: Vec<String> = self.meta.keys().filter(|k| !names.contains(k)).cloned().collect();
        for k in old {
            self.meta.remove(&k);
            let _ = std::fs::remove_file(thumb_path(&k));
        }
        let _ = std::fs::write(cache_dir().join("index.json"), serde_json::to_vec(&self.meta).unwrap_or_default());
        let total: u64 = items.iter().map(|i| i.1).sum();
        let list: Vec<Value> = items
            .iter()
            .take(400)
            .map(|(n, size, t)| {
                let m = self.meta.get(n).cloned().unwrap_or_default();
                json!({"name": n, "size": size, "time": t, "secs": m.secs, "w": m.w, "h": m.h, "game": if m.game.is_empty() { game_of(n) } else { m.game }})
            })
            .collect();
        self.core.emit(json!({"ev": "clips", "folder": dir.to_string_lossy(), "total": total, "clips": list}));
    }

    fn trim(&mut self, name: String, from: f64, to: f64) {
        let cfg = self.core.config().clips.clone();
        let Some(src) = clip_path(&cfg, &name) else { return };
        let core = self.core.clone();
        std::thread::spawn(move || {
            let base = name.trim_end_matches(".mp4").to_string();
            let out = free_name(src.parent().unwrap(), &format!("{base} cut"));
            let mut c = command_low();
            c.args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &format!("{from:.3}"), "-i"]).arg(&src);
            c.args(["-t", &format!("{:.3}", (to - from).max(0.2)), "-map", "0:v:0", "-map", "0:a?", "-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-pix_fmt", "yuv420p", "-threads", &cpu_threads().to_string(), "-c:a", "copy", "-movflags", "+faststart"]).arg(&out);
            report(&core, run_quiet(c, Duration::from_secs(1800)), &out, "trimmed");
        });
    }

    /// Re-encode to fit under a size limit, for chat programs that refuse big files.
    fn shrink(&mut self, name: String, mb: u32) {
        let cfg = self.core.config().clips.clone();
        let Some(src) = clip_path(&cfg, &name) else { return };
        let core = self.core.clone();
        std::thread::spawn(move || {
            let m = inspect(&src, Path::new(""));
            let base = name.trim_end_matches(".mp4").to_string();
            let out = free_name(src.parent().unwrap(), &format!("{base} {mb}MB"));
            let r = shrink_args(m.secs, m.h, mb, &src, &out, &cache_dir().join(format!("pass{}", std::process::id())));
            let mut res = Ok(String::new());
            for a in r {
                let mut c = command_low();
                c.args(a);
                res = run_quiet(c, Duration::from_secs(1800));
                if res.is_err() {
                    break;
                }
            }
            for f in ["-0.log", "-0.log.mbtree"] {
                let _ = std::fs::remove_file(cache_dir().join(format!("pass{}{f}", std::process::id())));
            }
            report(&core, res, &out, "shrunk");
        });
    }
}

pub fn shrink_args(secs: f64, h: u32, mb: u32, src: &Path, out: &Path, log: &Path) -> Vec<Vec<String>> {
    let secs = secs.max(0.5);
    let total = mb as f64 * 8_000.0 * 0.95 / secs; // kbit/s for everything
    let audio = if total < 700.0 { 64.0 } else { 128.0 };
    let video = (total - audio).max(80.0);
    let (nh, fps) = if video < 700.0 {
        (480, 30)
    } else if video < 2200.0 {
        (720, 30)
    } else if video < 5000.0 {
        (720, 60)
    } else {
        (1080, 60)
    };
    let nh = nh.min(if h > 0 { h } else { nh }) & !1;
    (1..=2)
        .map(|pass| {
            let mut a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-y", "-i"].iter().map(|s| s.to_string()).collect();
            a.push(src.to_string_lossy().into());
            for x in ["-map", "0:v:0", "-vf"] {
                a.push(x.into());
            }
            a.push(format!("fps={fps},scale=-2:{nh}"));
            a.extend(["-c:v", "libx264", "-preset", "fast", "-pix_fmt", "yuv420p", "-b:v"].map(String::from));
            a.push(format!("{video:.0}k"));
            a.extend(["-threads".to_string(), cpu_threads().to_string(), "-pass".into(), pass.to_string(), "-passlogfile".into(), log.to_string_lossy().into()]);
            if pass == 1 {
                a.extend(["-an", "-f", "null", "-"].map(String::from));
            } else {
                a.extend(["-map", "0:a:0?", "-c:a", "aac", "-b:a"].map(String::from));
                a.push(format!("{audio:.0}k"));
                a.extend(["-movflags".to_string(), "+faststart".into(), out.to_string_lossy().into()]);
            }
            a
        })
        .collect()
}

fn free_name(dir: &Path, base: &str) -> PathBuf {
    let mut p = dir.join(format!("{base}.mp4"));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{base} {i}.mp4"));
        i += 1;
    }
    p
}
fn report(core: &Arc<Core>, r: Result<String, String>, out: &Path, what: &str) {
    match r {
        Ok(_) => {
            let size = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
            core.emit(json!({"ev": "clip_saved", "how": what, "name": out.file_name().unwrap_or_default().to_string_lossy(), "size": size}));
            core.clips(Cmd::List);
        }
        Err(e) => {
            let _ = std::fs::remove_file(out);
            core.emit(json!({"ev": "clip_error", "what": "write", "detail": e}));
        }
    }
}
fn finish(core: &Arc<Core>, ok: Result<(), String>, tmp: &Path, dir: &Path, name: &str, how: &str) {
    let out = free_name(dir, name);
    let r = ok.and_then(|_| {
        let mut c = command_low();
        c.args(["-hide_banner", "-loglevel", "error", "-y", "-fflags", "+genpts+discardcorrupt", "-i"]).arg(tmp);
        c.args(["-map", "0", "-c", "copy", "-avoid_negative_ts", "make_zero", "-tag:v", if hevc(tmp) { "hvc1" } else { "avc1" }, "-movflags", "+faststart"]).arg(&out);
        run_quiet(c, Duration::from_secs(600))
    });
    if r.is_ok() || !how.starts_with("rec") {
        let _ = std::fs::remove_file(tmp);
    }
    report(core, r, &out, how);
}
/// Stream type 0x24 in the program table means HEVC.
fn hevc(ts: &Path) -> bool {
    let mut b = vec![0u8; 188 * 8];
    let n = std::fs::File::open(ts).and_then(|mut f| f.read(&mut b)).unwrap_or(0);
    b[..n].chunks_exact(188).any(|p| p[0] == 0x47 && p[1] & 0x40 != 0 && p[1] & 0x1F != 0 && p[4] == 0 && p[5] == 2 && p.windows(3).skip(12).take(30).any(|w| w[0] == 0x24 && w[1] & 0xE0 == 0xE0))
}
fn game_of(name: &str) -> String {
    // "Game Name 2026-12-26 08-41-12.mp4"
    let b = name.trim_end_matches(".mp4");
    match b.char_indices().find(|(i, _)| b.get(*i..*i + 11).map(|s| { let c = s.as_bytes(); c[0] == b' ' && c[1..5].iter().all(u8::is_ascii_digit) && c[5] == b'-' && c[8] == b'-' }).unwrap_or(false)) {
        Some((i, _)) => b[..i].to_string(),
        None => String::new(),
    }
}
/// Length and size of a video, plus a small picture of its middle.
fn inspect(p: &Path, thumb: &Path) -> Meta {
    let mut m = Meta::default();
    let s = full_info(p);
    parse_info(&s, &mut m);
    if !thumb.as_os_str().is_empty() && !thumb.exists() {
        let mut c = command_low();
        c.args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &format!("{:.2}", m.secs * 0.6), "-i"]).arg(p);
        c.args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "5"]).arg(thumb);
        let _ = run_quiet(c, Duration::from_secs(15));
    }
    m
}
fn full_info(p: &Path) -> String {
    let mut c = command_low();
    c.args(["-hide_banner", "-i"]).arg(p);
    c.stdin(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stderr).to_string()).unwrap_or_default()
}
fn parse_info(s: &str, m: &mut Meta) {
    if let Some(i) = s.find("Duration: ") {
        let t: Vec<f64> = s[i + 10..].split(',').next().unwrap_or("").split(':').filter_map(|x| x.trim().parse().ok()).collect();
        if t.len() == 3 {
            m.secs = t[0] * 3600.0 + t[1] * 60.0 + t[2];
        }
    }
    if let Some(l) = s.lines().find(|l| l.contains("Video:")) {
        for w in l.split([' ', ',']) {
            if let Some((a, b)) = w.split_once('x') {
                if let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) {
                    if a > 15 && b > 15 {
                        m.w = a;
                        m.h = b;
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen() -> Screen {
        Screen { adapter: 0, output: 1, w: 2560, h: 1440, hz: 165, main: true, gpu: "nvidia".into(), gpu_name: "x".into() }
    }
    #[test]
    fn route_order() {
        let r = routes(&Clips::default(), &screen());
        assert_eq!((r[0].grab.as_str(), r[0].enc.as_str()), ("gpu", "h264_nvenc"));
        assert_eq!(r.last().unwrap().grab, "gdi");
        let c = Clips { encoder: "cpu".into(), ..Default::default() };
        assert_eq!(routes(&c, &screen())[0].enc, "libx264");
    }
    #[test]
    fn arguments() {
        let c = Clips::default();
        let a = args(&c, &screen(), &routes(&c, &screen())[0], 100.0, false).join(" ");
        assert!(a.contains("ddagrab=output_idx=1:framerate=60") && a.contains("scale_d3d11=width=1920:height=1080:format=nv12") && a.contains("-g 60"), "{a}");
        assert!(!a.contains("hwdownload"));
        assert_eq!(out_size(&Clips { height: 0, ..Default::default() }, &screen()), (2560, 1440));
    }
    #[test]
    fn names() {
        assert_eq!(game_of("Rocket League 2026-12-26 08-41-12.mp4"), "Rocket League");
        assert_eq!(game_of("holiday.mp4"), "");
        let c = Clips { folder: "C:\\x".into(), ..Default::default() };
        assert!(clip_path(&c, "..\\a.mp4").is_none() && clip_path(&c, "a/b.mp4").is_none());
        let mut m = Meta::default();
        parse_info("  Duration: 00:01:02.50, start: 0\n  Stream #0:0: Video: h264 (High), yuv420p, 1920x1080 [SAR 1:1], 60 fps", &mut m);
        assert_eq!((m.secs, m.w, m.h), (62.5, 1920, 1080));
    }
}
