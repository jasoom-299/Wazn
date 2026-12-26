//! The audio thread. One loop, 100 times a second, and only while something needs it.
//!
//! microphone -> voice chain --+--> virtual cable (what friends hear)
//! shared programs ------------+
//! programs with effects ------> your headphones
use crate::win::audio::*;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use wazn_dsp::cfg::{FxCfg, MicCfg};
use wazn_dsp::chain::{FxChain, MicChain};
use wazn_dsp::dynamics::Limiter;
use wazn_dsp::fifo::AsyncFifo;
use wazn_dsp::{db_to_lin, peak, BLOCK};

pub const CHANNELS: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct ChanParams {
    pub own: f32,
    pub share: bool,
    pub share_vol: f32,
    pub fx: FxCfg,
    /// effects are really running (a parking output exists)
    pub fx_live: bool,
    /// where this channel is heard when it has effects; None = the headphones
    pub out: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// device ids; None = do not open
    pub mic: Option<String>,
    pub voice_out: Option<String>,
    pub headphones: Option<String>,
    /// output whose complete sound goes into clips
    pub listen: Option<String>,
    pub mic_cfg: MicCfg,
    pub monitor: Option<f32>,
    pub chans: Vec<ChanParams>,
    pub share_on: bool,
    pub duck: Option<f32>,
    pub through_mute: bool,
}
impl Default for Params {
    fn default() -> Self {
        Params { mic: None, voice_out: None, headphones: None, listen: None, mic_cfg: MicCfg::default(), monitor: None, chans: vec![], share_on: false, duck: None, through_mute: true }
    }
}

pub enum Msg {
    Params(Box<Params>),
    Add { pid: u32, chan: usize, cap: Capture },
    /// what to multiply a program's sound with to undo our own fader in Windows
    Level { pid: u32, gain: f32 },
    Move { pid: u32, chan: usize },
    Remove { pid: u32 },
    ClipSink(Option<SyncSender<Vec<f32>>>),
    /// a sound of the board, 16-bit stereo at 48 kHz
    Play { id: String, pcm: Arc<Vec<i16>>, friends: f32, me: f32 },
    /// one sound, or all of them
    Stop(Option<String>),
    Try(Try),
    Quit,
}

/// The microphone trial: say something, then hear it the way friends would.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Try {
    Record,
    /// play the take in a circle; true = through the whole voice chain
    Play(bool),
    /// stop playing, keep the take
    Pause,
    End,
}
/// Longest take, in blocks.
const TAKE: usize = 8 * 100;

/// Numbers the window shows. Written by the audio thread, read by anyone.
#[derive(Default)]
pub struct Live {
    pub mic_in: AtomicU32,
    pub mic_out: AtomicU32,
    pub voice: AtomicU32,
    pub reduction: AtomicU32,
    pub gate_thr: AtomicU32,
    pub gate_open: AtomicBool,
    pub hits: AtomicU32,
    pub friends: AtomicU32,
    pub load: AtomicU32,
    pub blocks: AtomicU64,
    pub glitches: AtomicU64,
    /// gaps in what the microphone delivered
    pub mic_gaps: AtomicU64,
    /// the delay from microphone to friends, in ms
    pub delay: AtomicU32,
    pub running: AtomicBool,
    pub mic_ok: AtomicBool,
    pub voice_ok: AtomicBool,
    /// recent voice for the live spectrum, filled only while the window asks for it
    pub want_wave: AtomicBool,
    pub wave: Mutex<Vec<f32>>,
    pub error: Mutex<String>,
    /// microphone trial: 0 nothing, 1 recording, 2 a take is waiting, 3 plays it raw, 4 plays it finished
    pub trial: AtomicU32,
    /// how far, 0..1
    pub trial_at: AtomicU32,
    /// what the take was like: loudness of the voice, of the room, and the highest peak, in dB
    pub trial_voice: AtomicU32,
    pub trial_room: AtomicU32,
    pub trial_peak: AtomicU32,
    /// sounds that play right now
    pub playing: Mutex<Vec<String>>,
}
fn put(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Relaxed);
}
pub fn get(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}

struct App {
    pid: u32,
    chan: usize,
    cap: Capture,
    fifo: AsyncFifo,
    gain: f32,
    gain_now: f32,
}

struct Chan {
    fx: FxChain,
    own_now: f32,
    share_now: f32,
}

/// The microphone may be stereo, or an interface with a voice on one side only.
#[derive(Default)]
struct MonoMix {
    l: f32,
    r: f32,
}
impl MonoMix {
    fn mix(&mut self, x: &[f32], out: &mut Vec<f32>) {
        let (mut l, mut r) = (1e-12f32, 1e-12f32);
        for f in x.chunks_exact(2) {
            l += f[0] * f[0];
            r += f[1] * f[1];
        }
        self.l += (l - self.l) * 0.02;
        self.r += (r - self.r) * 0.02;
        let (a, b) = if self.r < self.l * 0.001 {
            (1.0, 0.0)
        } else if self.l < self.r * 0.001 {
            (0.0, 1.0)
        } else {
            (0.5, 0.5)
        };
        out.clear();
        out.extend(x.chunks_exact(2).map(|f| f[0] * a + f[1] * b));
    }
}

struct Out {
    dev: Render,
    fifo: AsyncFifo,
}
impl Out {
    fn new(dev: Render) -> Out {
        Out { dev, fifo: AsyncFifo::new(2, 480) }
    }
    fn pump(&mut self, live: &Live) -> windows::core::Result<()> {
        let room = self.dev.room()?;
        if room >= 120 {
            let f = &mut self.fifo;
            self.dev.write(room, |b| {
                let was = f.primed();
                if !f.pull(b) && was {
                    live.glitches.fetch_add(1, Relaxed);
                }
            })?;
        }
        Ok(())
    }
}

/// One pair of ears: an output device and what is mixed for it.
struct Phone {
    id: String,
    out: Option<Out>,
    retry: Option<Instant>,
    l: Vec<f32>,
    r: Vec<f32>,
    lim: Limiter,
}

struct Playing {
    id: String,
    pcm: Arc<Vec<i16>>,
    at: usize,
    friends: f32,
    me: f32,
    /// blocks left of the fade-out after "stop"
    fade: Option<u32>,
}

/// Loudness of the voice and of the room in a take: the loud and the quiet end of its 10 ms pieces.
pub fn judge(take: &[f32]) -> (f32, f32, f32) {
    let mut e: Vec<f32> = take.chunks_exact(BLOCK).map(|b| wazn_dsp::lin_to_db(wazn_dsp::rms(b)).max(-100.0)).collect();
    if e.is_empty() {
        return (-100.0, -100.0, -100.0);
    }
    e.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f32| e[((e.len() - 1) as f32 * q) as usize];
    (at(0.85), at(0.10), wazn_dsp::lin_to_db(peak(take)).max(-100.0))
}

struct Io {
    en: windows::Win32::Media::Audio::IMMDeviceEnumerator,
    mic: Option<Capture>,
    mic_fifo: AsyncFifo,
    mono: MonoMix,
    voice_out: Option<Out>,
    phones: Vec<Phone>,
    listen: Option<Capture>,
    listen_fifo: AsyncFifo,
    retry: [Option<Instant>; 3],
}

/// Precise 10 ms ticks without raising the timer rate of the whole computer.
struct Ticker(windows::Win32::Foundation::HANDLE);
impl Ticker {
    fn new() -> Ticker {
        use windows::Win32::System::Threading::*;
        unsafe {
            let h = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
                .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0));
            Ticker(h.unwrap_or_default())
        }
    }
    fn wait(&self, us: i64) {
        use windows::Win32::System::Threading::*;
        let us = us.max(500);
        unsafe {
            let due = -us * 10;
            if self.0.is_invalid() || SetWaitableTimer(self.0, &due, 0, None, None, false).is_err() {
                std::thread::sleep(std::time::Duration::from_micros(us as u64));
            } else {
                WaitForSingleObject(self.0, 50);
            }
        }
    }
}

pub fn spawn(rx: Receiver<Msg>, live: Arc<Live>, gone: Sender<()>) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("audio".into())
        .stack_size(8 << 20)
        .spawn(move || {
            com_init();
            wazn_dsp::flush_tiny_numbers();
            unsafe {
                use windows::Win32::System::Threading::*;
                let mut idx = 0;
                let _ = AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut idx);
            }
            run(rx, live, gone)
        })
        .expect("audio thread")
}

fn run(rx: Receiver<Msg>, live: Arc<Live>, gone: Sender<()>) {
    let Ok(en) = enumerator() else {
        *live.error.lock().unwrap() = "audio service".into();
        return;
    };
    let mut p = Params::default();
    let mut io = Io {
        en,
        mic: None,
        mic_fifo: AsyncFifo::new(1, 480),
        mono: MonoMix::default(),
        voice_out: None,
        phones: vec![],
        listen: None,
        listen_fifo: AsyncFifo::new(2, 960),
        retry: [None; 3],
    };
    let mut chain = MicChain::default();
    let mut chans: Vec<Chan> = (0..CHANNELS).map(|_| Chan { fx: FxChain::default(), own_now: 0.0, share_now: 0.0 }).collect();
    let mut apps: Vec<App> = vec![];
    let mut clip: Option<SyncSender<Vec<f32>>> = None;
    let mut out_lim = Limiter::new(-1.0);
    let tick = Ticker::new();

    let mut voice = vec![0.0f32; BLOCK];
    let mut pull2 = vec![0.0f32; BLOCK * 2];
    let mut cl = vec![vec![0.0f32; BLOCK]; CHANNELS];
    let mut cr = vec![vec![0.0f32; BLOCK]; CHANNELS];
    let (mut fl, mut fr) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut inter = vec![0.0f32; BLOCK * 2];
    let mut mono = vec![];
    let mut duck = 1.0f32;
    let mut voice_hold = 0u32;
    let mut mon_now = 0.0f32;
    // channels whose programs are silent need no effects
    let mut silent = [u32::MAX; CHANNELS];
    let mut sounds: Vec<Playing> = vec![];
    let mut trial = 0u32;
    let mut take: Vec<f32> = vec![];
    let mut take_at = 0usize;
    let mut rounds = 0u32;
    // the voice settings in use: during a trial the mute button must not silence the take
    let mut voice_cfg = MicCfg::default();

    let mut t0 = Instant::now();
    let mut done: u64 = 0;
    let mut load = 0.0f32;
    loop {
        // --- orders ---
        let busy = p.mic.is_some() || p.voice_out.is_some() || p.listen.is_some() || clip.is_some() || !apps.is_empty() || p.chans.iter().any(|c| c.fx_live) || !sounds.is_empty() || trial > 2;
        live.running.store(busy, Relaxed);
        loop {
            let m = if busy {
                match rx.try_recv() {
                    Ok(m) => m,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => return,
                }
            } else {
                // nothing to do: sleep until told otherwise, zero processor time
                io.mic = None;
                io.voice_out = None;
                io.phones.clear();
                io.listen = None;
                match rx.recv() {
                    Ok(m) => {
                        t0 = Instant::now();
                        done = 0;
                        m
                    }
                    Err(_) => return,
                }
            };
            match m {
                Msg::Params(n) => {
                    let n = *n;
                    if n.mic != p.mic {
                        io.mic = None;
                        io.mic_fifo.clear();
                        io.retry[0] = None;
                    }
                    if n.voice_out != p.voice_out {
                        io.voice_out = None;
                        io.retry[1] = None;
                    }
                    if n.listen != p.listen {
                        io.listen = None;
                        io.listen_fifo.clear();
                        io.retry[2] = None;
                    }
                    chain.configure(&n.mic_cfg);
                    voice_cfg = MicCfg { mute: n.mic_cfg.mute && trial == 0, ..n.mic_cfg.clone() };
                    for (c, q) in chans.iter_mut().zip(n.chans.iter()) {
                        c.fx.configure(&q.fx);
                    }
                    p = n;
                }
                Msg::Add { pid, chan, cap } => {
                    apps.retain(|a| a.pid != pid);
                    let ch = cap.ch;
                    apps.push(App { pid, chan: chan.min(CHANNELS - 1), cap, fifo: AsyncFifo::new(ch, 720), gain: 1.0, gain_now: 1.0 });
                }
                Msg::Level { pid, gain } => {
                    if let Some(a) = apps.iter_mut().find(|a| a.pid == pid) {
                        a.gain = gain;
                    }
                }
                Msg::Move { pid, chan } => {
                    if let Some(a) = apps.iter_mut().find(|a| a.pid == pid) {
                        a.chan = chan.min(CHANNELS - 1);
                    }
                }
                Msg::Remove { pid } => apps.retain(|a| a.pid != pid),
                Msg::ClipSink(s) => clip = s,
                Msg::Play { id, pcm, friends, me } => {
                    // pressed again: from the start, not on top of itself
                    sounds.retain(|s| s.id != id);
                    if sounds.len() < 12 {
                        sounds.push(Playing { id, pcm, at: 0, friends, me, fade: None });
                    }
                    told(&live, &sounds);
                }
                Msg::Stop(id) => {
                    for s in sounds.iter_mut().filter(|s| id.as_ref().map(|i| *i == s.id).unwrap_or(true)) {
                        s.fade = s.fade.or(Some(4));
                    }
                }
                Msg::Try(t) => {
                    trial = match t {
                        Try::Record => {
                            take.clear();
                            1
                        }
                        Try::Play(done) if !take.is_empty() => {
                            if trial < 3 {
                                take_at = 0;
                                rounds = 0;
                            }
                            if done { 4 } else { 3 }
                        }
                        Try::Pause if trial > 2 => 2,
                        _ => {
                            // stopping a recording early keeps what was said
                            if trial == 1 && take.len() > BLOCK * 60 { judged(&live, &take); 2 } else { 0 }
                        }
                    };
                    if trial == 0 {
                        take = vec![];
                    }
                    voice_cfg = MicCfg { mute: p.mic_cfg.mute && trial == 0, ..p.mic_cfg.clone() };
                    live.trial.store(trial, Relaxed);
                }
                Msg::Quit => return,
            }
            if !busy {
                break;
            }
        }
        if !busy {
            continue;
        }

        // --- devices ---
        open_missing(&mut io, &p, &live, trial > 2 || !sounds.is_empty());
        if let Some(m) = &mut io.mic {
            let (f, mm) = (&mut io.mic_fifo, &mut io.mono);
            if m.drain(|x| {
                mm.mix(x, &mut mono);
                f.push(&mono);
            })
            .is_err()
            {
                io.mic = None;
                io.mic_fifo.clear();
                let _ = gone.send(());
            }
        }
        if let Some(m) = &mut io.listen {
            let f = &mut io.listen_fifo;
            if m.drain(|x| f.push(x)).is_err() {
                io.listen = None;
                let _ = gone.send(());
            }
        }
        apps.retain_mut(|a| {
            let f = &mut a.fifo;
            a.cap.drain(|x| f.push(x)).is_ok()
        });

        // --- blocks that are due ---
        let due = (t0.elapsed().as_secs_f64() * 100.0) as u64;
        if due > done + 12 {
            // the computer slept or stalled: do not try to catch up
            done = due - 1;
        }
        while done < due {
            done += 1;
            let work = Instant::now();
            if io.mic.is_some() {
                io.mic_fifo.pull(&mut voice);
            } else {
                voice.fill(0.0);
            }
            if trial == 1 {
                take.extend_from_slice(&voice);
                put(&live.trial_at, take.len() as f32 / (TAKE * BLOCK) as f32);
                if take.len() >= TAKE * BLOCK {
                    judged(&live, &take);
                    trial = 2;
                    live.trial.store(2, Relaxed);
                }
            } else if trial > 2 {
                // the take goes round in a circle, with a short pause, in place of the microphone
                let gap = 60 * BLOCK;
                match take.get(take_at..take_at + BLOCK) {
                    Some(b) => voice.copy_from_slice(b),
                    None => voice.fill(0.0),
                }
                put(&live.trial_at, (take_at as f32 / take.len() as f32).min(1.0));
                take_at += BLOCK;
                if take_at >= take.len() + gap {
                    take_at = 0;
                    rounds += 1;
                    if rounds >= 12 {
                        trial = 2;
                        live.trial.store(2, Relaxed);
                    }
                }
            }
            let m = if trial == 3 || io.mic.is_none() && trial < 3 {
                Default::default()
            } else {
                chain.process(&voice_cfg, &mut voice);
                chain.meters
            };
            // while you listen to a take, and while you are muted, friends hear nothing of it
            let to_friends = trial < 3 && !(trial > 0 && p.mic_cfg.mute);

            for c in 0..CHANNELS {
                cl[c].fill(0.0);
                cr[c].fill(0.0);
            }
            for a in apps.iter_mut() {
                if !a.fifo.pull(&mut pull2) && !a.fifo.primed() && peak(&pull2) == 0.0 {
                    continue;
                }
                // Windows hands us the sound after its own volume; undo that so friends get the
                // full signal whatever the loudness in your headphones is
                let (g0, g1) = (a.gain_now, a.gain);
                a.gain_now = a.gain;
                for i in 0..BLOCK {
                    let g = g0 + (g1 - g0) * (i as f32 + 1.0) / BLOCK as f32;
                    cl[a.chan][i] += pull2[i * 2] * g;
                    cr[a.chan][i] += pull2[i * 2 + 1] * g;
                }
            }

            fl.fill(0.0);
            fr.fill(0.0);
            for h in io.phones.iter_mut() {
                h.l.fill(0.0);
                h.r.fill(0.0);
            }
            // speaking? then make room for the voice
            if m.voice > 0.55 && m.output > 0.02 {
                voice_hold = 35;
            } else {
                voice_hold = voice_hold.saturating_sub(1);
            }
            let duck_to = match p.duck {
                Some(a) if voice_hold > 0 && !p.mic_cfg.mute => db_to_lin(-24.0 * a / 100.0),
                _ => 1.0,
            };
            let d0 = duck;
            duck += (duck_to - duck) * if duck_to < duck { 0.25 } else { 0.04 };
            for (c, q) in p.chans.iter().enumerate().take(CHANNELS) {
                let st = &mut chans[c];
                if q.fx_live {
                    silent[c] = if peak(&cl[c]) == 0.0 && peak(&cr[c]) == 0.0 { silent[c].saturating_add(1) } else { 0 };
                    let (a, b) = (st.own_now, q.own);
                    st.own_now = b;
                    // a second after the last sound every echo and filter has died away
                    if silent[c] < 100 {
                        st.fx.process(&q.fx, &mut cl[c], &mut cr[c]);
                        if let Some(h) = ears(&mut io.phones, q.out.as_ref().or(p.headphones.as_ref())) {
                            add(h, &cl[c], &cr[c], a, b);
                        }
                    }
                }
                let to = if q.share && p.share_on && (!p.mic_cfg.mute || p.through_mute) { q.share_vol } else { 0.0 };
                let from = st.share_now;
                st.share_now = to;
                if from > 0.0 || to > 0.0 {
                    for i in 0..BLOCK {
                        let t = (i as f32 + 1.0) / BLOCK as f32;
                        let g = (from + (to - from) * t) * (d0 + (duck - d0) * t);
                        fl[i] += cl[c][i] * g;
                        fr[i] += cr[c][i] * g;
                    }
                }
            }

            // to friends
            if to_friends {
                for i in 0..BLOCK {
                    fl[i] += voice[i];
                    fr[i] += voice[i];
                }
            }
            // --- the sound board ---
            if !sounds.is_empty() {
                let n = sounds.len();
                for s in sounds.iter_mut() {
                    let (g0, g1) = match s.fade {
                        Some(k) => (k as f32 / 4.0, k.saturating_sub(1) as f32 / 4.0),
                        None => (1.0, 1.0),
                    };
                    let part = s.pcm.get(s.at..).unwrap_or(&[]);
                    let (mut sl, mut sr) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
                    for (i, f) in part.chunks_exact(2).take(BLOCK).enumerate() {
                        let g = (g0 + (g1 - g0) * i as f32 / BLOCK as f32) / 32768.0;
                        sl[i] = f[0] as f32 * g;
                        sr[i] = f[1] as f32 * g;
                    }
                    for i in 0..BLOCK {
                        fl[i] += sl[i] * s.friends;
                        fr[i] += sr[i] * s.friends;
                    }
                    if let Some(h) = ears(&mut io.phones, p.headphones.as_ref()) {
                        add(h, &sl, &sr, s.me, s.me);
                    }
                    s.at += BLOCK * 2;
                    if let Some(k) = &mut s.fade {
                        *k = k.saturating_sub(1);
                    }
                }
                sounds.retain(|s| s.at < s.pcm.len() && s.fade != Some(0));
                if sounds.len() != n {
                    told(&live, &sounds);
                }
            }
            out_lim.process(&mut [&mut fl, &mut fr]);
            if let Some(o) = &mut io.voice_out {
                for i in 0..BLOCK {
                    inter[i * 2] = fl[i];
                    inter[i * 2 + 1] = fr[i];
                }
                o.fifo.push(&inter);
            }
            // to your ears
            let mt = if trial > 2 { 1.0 } else { p.monitor.unwrap_or(0.0) };
            if mt > 0.0 || mon_now > 0.0 {
                if let Some(h) = ears(&mut io.phones, p.headphones.as_ref()) {
                    add(h, &voice, &voice, mon_now, mt);
                }
                mon_now = mt;
            }
            for h in io.phones.iter_mut() {
                h.lim.process(&mut [&mut h.l, &mut h.r]);
                if let Some(o) = &mut h.out {
                    for i in 0..BLOCK {
                        inter[i * 2] = h.l[i];
                        inter[i * 2 + 1] = h.r[i];
                    }
                    o.fifo.push(&inter);
                }
            }
            // to the clip encoder: computer sound on 1-2, voice on 3-4
            if let Some(s) = &clip {
                io.listen_fifo.pull(&mut pull2);
                let mut b = Vec::with_capacity(BLOCK * 4);
                for i in 0..BLOCK {
                    b.extend_from_slice(&[pull2[i * 2], pull2[i * 2 + 1], voice[i], voice[i]]);
                }
                if let Err(std::sync::mpsc::TrySendError::Disconnected(_)) = s.try_send(b) {
                    clip = None;
                }
            }

            put(&live.mic_in, m.input.max(get(&live.mic_in) * 0.9));
            put(&live.mic_out, m.output.max(get(&live.mic_out) * 0.9));
            put(&live.friends, peak(&fl).max(get(&live.friends) * 0.9));
            put(&live.voice, m.voice);
            put(&live.reduction, m.reduction);
            put(&live.gate_thr, m.gate_threshold);
            live.gate_open.store(m.gate_open, Relaxed);
            live.hits.store(m.hits, Relaxed);
            live.blocks.fetch_add(1, Relaxed);
            if live.want_wave.load(Relaxed) {
                let mut w = live.wave.lock().unwrap();
                w.extend_from_slice(&voice);
                let n = w.len();
                if n > 4096 {
                    w.drain(..n - 4096);
                }
            }
            // averaged over about three seconds, so that the number in the settings can be read
            load += (work.elapsed().as_secs_f32() / 0.01 - load) * 0.0035;
            put(&live.load, load);
        }

        // --- outputs ---
        if let Some(o) = &mut io.voice_out {
            if o.pump(&live).is_err() {
                io.voice_out = None;
                let _ = gone.send(());
            }
        }
        for h in io.phones.iter_mut() {
            if h.out.as_mut().map(|o| o.pump(&live).is_err()).unwrap_or(false) {
                h.out = None;
                let _ = gone.send(());
            }
        }
        live.mic_gaps.store(io.mic_fifo.underruns + io.mic_fifo.drops, Relaxed);
        if let Some(o) = &io.voice_out {
            let c = &p.mic_cfg;
            let dsp = 6.5 + if c.ai.on { if c.ai.mode == "ultra" { 30.0 } else { 10.0 } } else { 0.0 } + if c.nr.on { 15.0 } else { 0.0 };
            put(&live.delay, 10.0 + dsp + (io.mic_fifo.delay() + o.fifo.delay() + o.dev.target as usize) as f32 / 48.0);
        }
        let next = (done + 1) as f64 / 100.0 - t0.elapsed().as_secs_f64();
        tick.wait((next * 1e6) as i64);
    }
}

/// Which sounds the window should show as playing.
fn told(live: &Live, s: &[Playing]) {
    *live.playing.lock().unwrap() = s.iter().map(|s| s.id.clone()).collect();
}
fn judged(live: &Live, take: &[f32]) {
    let (v, r, p) = judge(take);
    put(&live.trial_voice, v);
    put(&live.trial_room, r);
    put(&live.trial_peak, p);
}
fn ears<'a>(v: &'a mut [Phone], id: Option<&String>) -> Option<&'a mut Phone> {
    let id = id?;
    v.iter_mut().find(|h| h.id == *id)
}
fn add(h: &mut Phone, l: &[f32], r: &[f32], from: f32, to: f32) {
    for i in 0..BLOCK {
        let g = from + (to - from) * (i as f32 + 1.0) / BLOCK as f32;
        h.l[i] += l[i] * g;
        h.r[i] += r[i] * g;
    }
}

/// `ears_too`: something of ours has to be heard in the headphones right now.
fn open_missing(io: &mut Io, p: &Params, live: &Live, ears_too: bool) {
    // a device that failed is tried again every second, not a hundred times
    fn ready(r: &mut Option<Instant>) -> bool {
        let ok = r.map(|t| t.elapsed().as_millis() > 1000).unwrap_or(true);
        if ok {
            *r = Some(Instant::now());
        }
        ok
    }
    let fail = |what: &str, e: windows::core::Error| {
        *live.error.lock().unwrap() = format!("{what}: {:08X}", e.code().0);
    };
    if let (None, Some(id)) = (&io.mic, &p.mic) {
        if ready(&mut io.retry[0]) {
            match open_id(&io.en, id).and_then(|d| Capture::device(&d, 2, false)) {
                Ok(c) => {
                    io.mic = Some(c);
                    live.error.lock().unwrap().clear();
                }
                Err(e) => fail("mic", e),
            }
        }
    }
    live.mic_ok.store(io.mic.is_some(), Relaxed);
    if let (None, Some(id)) = (&io.voice_out, &p.voice_out) {
        if ready(&mut io.retry[1]) {
            match open_id(&io.en, id).and_then(|d| Render::device(&d, 25)) {
                Ok(r) => io.voice_out = Some(Out::new(r)),
                Err(e) => fail("voice", e),
            }
        }
    }
    live.voice_ok.store(io.voice_out.is_some(), Relaxed);
    // --- every output somebody listens to ---
    let main = (p.monitor.is_some() || ears_too).then_some(p.headphones.as_ref()).flatten();
    let mut want: Vec<&String> = main.into_iter().collect();
    for q in p.chans.iter().filter(|q| q.fx_live) {
        if let Some(id) = q.out.as_ref().or(p.headphones.as_ref()) {
            if !want.contains(&id) {
                want.push(id);
            }
        }
    }
    io.phones.retain(|h| want.contains(&&h.id));
    for id in want {
        if !io.phones.iter().any(|h| h.id == *id) {
            io.phones.push(Phone { id: id.clone(), out: None, retry: None, l: vec![0.0; BLOCK], r: vec![0.0; BLOCK], lim: Limiter::new(-0.3) });
        }
    }
    for h in io.phones.iter_mut().filter(|h| h.out.is_none()) {
        if ready(&mut h.retry) {
            match open_id(&io.en, &h.id).and_then(|d| Render::device(&d, 25)) {
                Ok(r) => h.out = Some(Out::new(r)),
                Err(e) => fail("headphones", e),
            }
        }
    }
    if let (None, Some(id)) = (&io.listen, &p.listen) {
        if ready(&mut io.retry[2]) {
            match open_id(&io.en, id).and_then(|d| Capture::device(&d, 2, true)) {
                Ok(c) => io.listen = Some(c),
                Err(e) => fail("listen", e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_take_is_judged() {
        // two seconds of quiet room, three of speech-like sound
        let mut x: Vec<f32> = (0..96_000).map(|i| if i % 2 == 0 { 0.001 } else { -0.001 }).collect();
        x.extend((0..144_000).map(|i| (i as f32 * 0.05).sin() * 0.1));
        let (v, r, p) = judge(&x);
        assert!((v + 23.0).abs() < 1.0 && (r + 60.0).abs() < 1.0 && (p + 20.0).abs() < 0.5, "{v} {r} {p}");
        assert_eq!(judge(&[]).0, -100.0);
    }
}
