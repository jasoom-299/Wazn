#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Wazn: mixer, microphone studio and clip saver for Windows.
mod apps;
mod classify;
mod clips;
mod config;
mod core;
mod engine;
mod host;
mod sounds;
mod spectrum;
mod update;
mod web;
mod win;

use std::sync::mpsc::channel;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let has = |f: &str| a.iter().any(|x| x == f);
    if has("--guard") {
        return guard(a.last().and_then(|p| p.parse().ok()).unwrap_or(0));
    }
    if has("--reset") {
        // used by the uninstaller: leave Windows exactly as we found it
        win::audio::com_init();
        win::sys::set_startup(false, false);
        unpark(true);
        return;
    }
    if has("--quit") {
        // used by the installer before it replaces the files
        unsafe {
            if let Ok(h) = FindWindowW(w!("WaznHidden"), None) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = PostMessageW(Some(h), win::hotkeys::QUIT, WPARAM(0), LPARAM(0));
                if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                    WaitForSingleObject(p, 9000);
                    let _ = CloseHandle(p);
                }
            }
        }
        return;
    }
    std::panic::set_hook(Box::new(|i| {
        let _ = std::fs::write(config::data_dir().join("crash.txt"), format!("{}\r\n{i}", win::sys::stamp()));
    }));

    let _mutex = unsafe {
        let m = CreateMutexW(None, true, w!("Local\\WaznRunning"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // already running: ask that copy to show its window
            if let Ok(h) = FindWindowW(w!("WaznHidden"), None) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(h), win::hotkeys::SHOW, WPARAM(0), LPARAM(0));
            }
            return;
        }
        m
    };

    let cfg = core::upgrade(config::load());
    let hidden = has("--hidden") && cfg.welcomed;
    let live = Arc::new(engine::Live::default());
    let (etx, erx) = channel();
    let (atx, arx) = channel();
    let (ctx, crx) = channel();
    let (utx, urx) = channel();
    let core = core::Core::new(cfg, live.clone(), etx, atx, ctx, utx);

    let (gone_tx, gone_rx) = channel();
    engine::spawn(erx, live, gone_tx);
    {
        // a device vanished: have the watcher look again at once
        let c = core.clone();
        std::thread::spawn(move || {
            while gone_rx.recv().is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(150));
                while gone_rx.try_recv().is_ok() {}
                c.apps(apps::Cmd::Config);
            }
        });
    }
    {
        let c = core.clone();
        let _ = std::thread::Builder::new().name("programs".into()).spawn(move || {
            win::audio::com_init();
            match apps::Watcher::new(c.clone()) {
                Ok(w) => w.run(arx),
                Err(e) => c.log(format!("audio service: {e}")),
            }
        });
    }
    {
        let c = core.clone();
        let _ = std::thread::Builder::new().name("clips".into()).spawn(move || clips::Clipper::new(c).run(crx));
    }
    {
        let c = core.clone();
        let _ = std::thread::Builder::new().name("update".into()).spawn(move || update::run(c, urx));
    }
    core.set_keys(win::hotkeys::spawn(core.clone()));
    host::run(core, hidden);
}

fn unpark(all: bool) {
    let f = config::data_dir().join("restore.json");
    let Some(mut v) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { return };
    let Some(parked) = v.get_mut("parked").and_then(|p| p.as_object_mut()) else { return };
    if parked.is_empty() {
        return;
    }
    let Some(pol) = win::policy::Policy::new() else { return };
    for (pid, (_, exe)) in win::proc::table() {
        let exe = exe.to_lowercase();
        if parked.contains_key(&exe) && pol.set(pid, None).is_ok() {
            parked.remove(&exe);
        }
    }
    if all && !parked.is_empty() {
        // some of those programs are closed; only the general reset reaches them
        let _ = pol.clear_all();
        parked.clear();
    }
    let _ = std::fs::write(&f, serde_json::to_vec(&v).unwrap_or_default());
}

fn guard(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, INFINITE);
            let _ = CloseHandle(h);
        }
        std::thread::sleep(std::time::Duration::from_millis(1500));
        // a new copy that is already running takes care of it itself
        if let Ok(m) = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\WaznRunning")) {
            let _ = CloseHandle(m);
            return;
        }
    }
    win::audio::com_init();
    unpark(false);
}
