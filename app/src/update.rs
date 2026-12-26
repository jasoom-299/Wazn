//! Finds newer versions among the project's GitHub releases, fetches the installer, checks it and
//! starts it. Nothing about the person or the computer is sent: it is one plain read of a public page.
use crate::core::Core;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Networking::WinHttp::*;

const FEED: &str = "https://api.github.com/repos/jasoom-299/Wazn/releases?per_page=20";
const FILES: &str = "https://github.com/jasoom-299/Wazn/releases/download/";
const ASSET: &str = "WaznSetup.exe";

pub enum Cmd {
    /// the window was opened
    Look,
    /// "check for updates" was pressed: look now, and answer also when there is nothing
    Ask,
    /// the person pressed the button
    Install,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub version: String,
    url: String,
    size: u64,
    sha256: String,
}

/// "v1.2.0-beta" -> (1, 2, 0)
fn number(s: &str) -> Option<(u32, u32, u32)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let s = s.split(['-', '+', ' ']).next()?;
    let mut p = s.split('.').map(|x| x.parse::<u32>());
    let a = p.next()?.ok()?;
    let b = p.next().unwrap_or(Ok(0)).ok()?;
    let c = p.next().unwrap_or(Ok(0)).ok()?;
    p.next().is_none().then_some((a, b, c))
}

/// The newest published release that is newer than `mine` and carries a complete, checkable installer.
fn newest(feed: &Value, mine: &str, files: &str) -> Option<Found> {
    let me = number(mine)?;
    let mut best: Option<((u32, u32, u32), Found)> = None;
    for r in feed.as_array()? {
        if r["draft"].as_bool() != Some(false) {
            continue;
        }
        let Some(v) = r["tag_name"].as_str().and_then(number) else { continue };
        if v <= me || best.as_ref().map(|b| v <= b.0).unwrap_or(false) {
            continue;
        }
        let Some(a) = r["assets"].as_array().and_then(|a| a.iter().find(|a| a["name"] == ASSET && a["state"] == "uploaded")) else { continue };
        let url = a["browser_download_url"].as_str().unwrap_or("");
        let sha = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or("");
        let size = a["size"].as_u64().unwrap_or(0);
        if !url.starts_with(files) || sha.len() != 64 || size == 0 || size > 300 << 20 {
            continue;
        }
        best = Some((v, Found { version: format!("{}.{}.{}", v.0, v.1, v.2), url: url.into(), size, sha256: sha.to_lowercase() }));
    }
    best.map(|b| b.1)
}

struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
fn opened(h: *mut c_void) -> Result<Handle> {
    if h.is_null() {
        Err(Error::from_win32())
    } else {
        Ok(Handle(h))
    }
}

/// Reads an address through Windows' own web stack (its certificates, its proxy settings).
fn fetch(url: &str, limit: u64, mut got: impl FnMut(&[u8]) -> std::result::Result<(), String>) -> std::result::Result<(), String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let (true, Some(r)) = (cfg!(feature = "dev"), url.strip_prefix("http://")) {
        (false, r)
    } else {
        return Err("address".into());
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse().unwrap_or(443)),
        None => (host, if secure { 443 } else { 80 }),
    };
    let run = || -> Result<Handle> {
        unsafe {
            let agent = HSTRING::from(concat!("Wazn/", env!("CARGO_PKG_VERSION")));
            let s = opened(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0)).or_else(|_| opened(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, None, None, 0)))?;
            WinHttpSetTimeouts(s.0, 8000, 8000, 15000, 20000)?;
            let c = opened(WinHttpConnect(s.0, &HSTRING::from(host), port, 0))?;
            let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
            let r = opened(WinHttpOpenRequest(c.0, w!("GET"), &HSTRING::from(format!("/{path}")), None, None, std::ptr::null(), flags))?;
            let head: Vec<u16> = "Accept: application/vnd.github+json, application/octet-stream\r\nCache-Control: no-cache\r\n".encode_utf16().collect();
            WinHttpSendRequest(r.0, Some(&head), None, 0, 0, 0)?;
            WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
            // the request keeps what it needs from its parents; they may only be closed after it
            let keep = Handle(r.0);
            std::mem::forget(r);
            KEEP.with(|k| *k.borrow_mut() = Some((c, s)));
            Ok(keep)
        }
    };
    thread_local!(static KEEP: std::cell::RefCell<Option<(Handle, Handle)>> = const { std::cell::RefCell::new(None) });
    let r = run().map_err(|e| format!("{:08X}", e.code().0))?;
    unsafe {
        let (mut code, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as *mut c_void), &mut len, std::ptr::null_mut()).map_err(|e| e.to_string())?;
        if code != 200 {
            return Err(format!("HTTP {code}"));
        }
        let mut b = vec![0u8; 128 * 1024];
        let mut total = 0u64;
        loop {
            let mut n = 0u32;
            WinHttpReadData(r.0, b.as_mut_ptr() as *mut c_void, b.len() as u32, &mut n).map_err(|e| format!("{:08X}", e.code().0))?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > limit {
                return Err("size".into());
            }
            got(&b[..n as usize])?;
        }
    }
    drop(r);
    KEEP.with(|k| *k.borrow_mut() = None);
    Ok(())
}

/// (release list, where installers must come from, the version we are)
fn places() -> (String, String, String) {
    #[allow(unused_mut)]
    let mut p = (FEED.to_string(), FILES.to_string(), env!("CARGO_PKG_VERSION").to_string());
    #[cfg(feature = "dev")]
    {
        let set = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
        if let Some(u) = set("WAZN_FEED") {
            (p.0, p.1) = (format!("{u}/releases.json"), format!("{u}/"));
        }
        if let Some(v) = set("WAZN_AS") {
            p.2 = v;
        }
    }
    p
}

fn look() -> std::result::Result<Option<Found>, String> {
    let (feed, files, mine) = places();
    let mut b = vec![];
    fetch(&feed, 8 << 20, |x| {
        b.extend_from_slice(x);
        Ok(())
    })?;
    let v: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
    Ok(newest(&v, &mine, &files))
}

fn folder() -> PathBuf {
    let d = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Wazn").join("update");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn install(core: &Arc<Core>, f: &Found) -> std::result::Result<(), String> {
    use std::io::Write;
    let p = folder().join(format!("WaznSetup-{}.exe", f.version));
    let mut out = std::fs::File::create(&p).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let (mut n, mut shown) = (0u64, 0u64);
    fetch(&f.url, f.size, |b| {
        out.write_all(b).map_err(|e| e.to_string())?;
        h.update(b);
        n += b.len() as u64;
        let pc = n * 100 / f.size;
        if pc != shown {
            shown = pc;
            core.set_update(json!({"ev": "update", "state": "downloading", "version": f.version, "pct": pc, "size": f.size}));
        }
        Ok(())
    })?;
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    let sum: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if n != f.size || sum != f.sha256 {
        // damaged or not the published file: never run it
        let _ = std::fs::remove_file(&p);
        return Err("checksum".into());
    }
    core.set_update(json!({"ev": "update", "state": "installing", "version": f.version}));
    // The installer asks this copy to close, replaces it and opens the new one.
    std::process::Command::new(&p).args(["/S", "/RELAUNCH"]).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn run(core: Arc<Core>, rx: Receiver<Cmd>) {
    // installers of earlier updates are no longer needed
    if let Ok(d) = std::fs::read_dir(folder()) {
        for e in d.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let mut found: Option<Found> = None;
    let mut last: Option<Instant> = None;
    let mut want = true;
    let mut asked = false;
    loop {
        if asked {
            // every press gets an answer, but nobody can hammer the page
            std::thread::sleep(last.map(|t| Duration::from_secs(2).saturating_sub(t.elapsed())).unwrap_or_default());
        }
        if asked || want && found.is_none() && last.map(|t| t.elapsed().as_secs() > 300).unwrap_or(true) {
            last = Some(Instant::now());
            match look() {
                Ok(Some(f)) => {
                    core.set_update(json!({"ev": "update", "state": "available", "version": f.version, "size": f.size}));
                    found = Some(f);
                }
                Ok(None) => {
                    if asked {
                        core.emit(json!({"ev": "update_checked", "ok": true}));
                    }
                }
                Err(e) => {
                    core.log(format!("update check: {e}"));
                    // no internet is no reason to bother anyone who did not ask
                    if asked {
                        core.emit(json!({"ev": "update_checked", "ok": false}));
                    }
                }
            }
        }
        (want, asked) = (false, false);
        match rx.recv_timeout(Duration::from_secs(6 * 3600)) {
            Ok(Cmd::Look) | Err(RecvTimeoutError::Timeout) => want = true,
            Ok(Cmd::Ask) => asked = true,
            Ok(Cmd::Install) => {
                if let Some(f) = &found {
                    match install(&core, f) {
                        Ok(()) => {
                            // still here after a minute: the installer did not manage
                            if let Err(RecvTimeoutError::Timeout) = rx.recv_timeout(Duration::from_secs(75)) {
                                core.set_update(json!({"ev": "update", "state": "failed", "version": f.version, "size": f.size, "why": "install"}));
                            }
                        }
                        Err(e) => {
                            core.log(format!("update: {e}"));
                            core.set_update(json!({"ev": "update", "state": "failed", "version": f.version, "size": f.size, "why": e}));
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rel(tag: &str, draft: bool, sha: &str, url: &str) -> Value {
        json!({"tag_name": tag, "draft": draft, "prerelease": true, "assets": [{"name": "WaznSetup.exe", "state": "uploaded", "size": 100, "digest": sha, "browser_download_url": url}]})
    }
    #[test]
    fn versions() {
        assert_eq!(number("v1.0.0-beta"), Some((1, 0, 0)));
        assert_eq!(number("1.10"), Some((1, 10, 0)));
        assert_eq!(number("latest"), None);
        assert!(number("v1.10.0") > number("v1.9.9"));
    }
    #[test]
    fn only_real_newer_releases_count() {
        let sha = format!("sha256:{}", "ab".repeat(32));
        let u = |t: &str| format!("{FILES}{t}/WaznSetup.exe");
        let f = json!([
            rel("v1.0.0-beta", false, &sha, &u("v1.0.0-beta")),
            rel("v1.2.0", false, &sha, &u("v1.2.0")),
            rel("v1.3.0", false, &sha, &u("v1.3.0")),
            rel("v9.0.0", true, &sha, &u("v9.0.0")),
            rel("v8.0.0", false, "", &u("v8.0.0")),
            rel("v7.0.0", false, &sha, "https://evil.example/WaznSetup.exe"),
        ]);
        assert_eq!(newest(&f, "1.1.0", FILES).unwrap().version, "1.3.0");
        assert!(newest(&f, "1.3.0", FILES).is_none());
        assert!(newest(&json!({"message": "rate limit"}), "1.0.0", FILES).is_none());
    }
}
