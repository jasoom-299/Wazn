//! Pretend programs for automated tests on a system without per-program volume. Never in a release.
//! Each one plays a tone through its own real audio session, and the same tone untouched into a
//! "Tap" device that stands in for Windows' per-program capture.
use super::audio::*;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use windows::core::GUID;
use windows::Win32::Media::Audio::*;

pub struct Fake {
    pub pid: u32,
    pub path: &'static str,
    pub name: &'static str,
    hz: f32,
    vol: ISimpleAudioVolume,
}
unsafe impl Send for Fake {}
unsafe impl Sync for Fake {}
static LIST: OnceLock<Vec<Fake>> = OnceLock::new();
static PARKED: Mutex<Option<HashSet<u32>>> = Mutex::new(None);

pub fn enabled() -> bool {
    std::env::var_os("WAZN_FAKE").is_some()
}
pub fn park(pid: u32, device: Option<&str>) {
    // told on the console, so that a test can read where every program was sent
    let name = device.map(|d| enumerator().map(|e| list(&e, eRender)).unwrap_or_default().into_iter().find(|x| x.id == d).map(|x| x.name).unwrap_or_default());
    println!("route {pid} -> {}", name.as_deref().unwrap_or("default"));
    let on = name.map(|n| n.contains("S/PDIF")).unwrap_or(false);
    let mut g = PARKED.lock().unwrap();
    let s = g.get_or_insert_with(HashSet::new);
    if on { s.insert(pid); } else { s.remove(&pid); }
}
fn all() -> &'static Vec<Fake> {
    LIST.get_or_init(|| {
        if !enabled() {
            return vec![];
        }
        let en = enumerator().unwrap();
        let outs = list(&en, eRender);
        let main = outs.iter().find(|d| d.default).unwrap().id.clone();
        [
            (900_001u32, "D:\\SteamLibrary\\steamapps\\common\\Test Game\\testgame.exe", "Test Game", 400.0f32),
            (900_002, "C:\\Users\\x\\AppData\\Local\\Discord\\Discord.exe", "Discord", 1000.0),
            (900_003, "C:\\Users\\x\\AppData\\Roaming\\Spotify\\Spotify.exe", "Spotify", 2500.0),
            (900_004, "C:\\Program Files\\Google\\Chrome\\chrome.exe", "Google Chrome", 0.0),
        ]
        .into_iter()
        .map(|(pid, path, name, hz)| {
            let guid = GUID::from_u128(0x7000_0000_0000_0000_0000_0000_0000_0000 + pid as u128);
            let (r, vol) = Render::with_session(&open_id(&en, &main).unwrap(), 60, &guid).unwrap();
            let tap = outs.iter().find(|d| d.name.contains(&format!("Tap {name}"))).map(|d| Render::device(&open_id(&en, &d.id).unwrap(), 60).unwrap());
            struct S(Vec<(Render, bool)>);
            unsafe impl Send for S {}
            let mut s = S(std::iter::once((r, true)).chain(tap.map(|t| (t, false))).collect());
            std::thread::spawn(move || {
                com_init();
                let s = &mut s;
                let mut n = vec![0u64; s.0.len()];
                loop {
                    let off = PARKED.lock().unwrap().as_ref().map(|p| p.contains(&pid)).unwrap_or(false);
                    for (i, (r, direct)) in s.0.iter_mut().enumerate() {
                        let room = r.room().unwrap_or(0);
                        let g = if off && *direct { 0.0 } else { 0.2 };
                        let k = &mut n[i];
                        let _ = r.write(room, |b| {
                            for f in b.chunks_mut(2) {
                                let v = (2.0 * std::f64::consts::PI * hz as f64 * (*k % 48000) as f64 / 48000.0).sin() as f32 * g;
                                f[0] = v;
                                f[1] = v;
                                *k += 1;
                            }
                        });
                    }
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            });
            Fake { pid, path, name, hz, vol }
        })
        .collect()
    })
}
pub fn sessions() -> Vec<Session> {
    let mut v: Vec<Session> = all().iter().map(|f| Session { key: f.name.into(), pid: f.pid, active: f.hz > 0.0, system: false, vol: f.vol.clone(), meter: None }).collect();
    // Windows' own sounds
    if let Some(f) = all().last() {
        v.push(Session { key: "system".into(), pid: 0, active: false, system: true, vol: f.vol.clone(), meter: None });
    }
    v
}
pub fn path(pid: u32) -> Option<(&'static str, &'static str)> {
    if pid < 900_000 { return None; }
    all().iter().find(|f| f.pid == pid).map(|f| (f.path, f.name))
}
pub fn capture(pid: u32) -> windows::core::Result<Capture> {
    let en = enumerator()?;
    let name = path(pid).map(|p| p.1).unwrap_or("");
    let d = list(&en, eCapture).into_iter().find(|d| d.name.contains(&format!("Tap {name}"))).ok_or(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    Capture::device(&open_id(&en, &d.id)?, 2, false)
}
pub fn loopback() -> windows::core::Result<Capture> {
    let en = enumerator()?;
    let d = list(&en, eCapture).into_iter().find(|d| d.name.contains("Loop")).ok_or(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    Capture::device(&open_id(&en, &d.id)?, 2, false)
}
