//! Files for the window, and a private local page for computers without WebView2.
use crate::clips;
use crate::core::Core;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

pub const PAGE: &str = include_str!("../../ui/index.html");

pub struct Resp {
    pub status: u16,
    pub kind: &'static str,
    pub range: Option<String>,
    /// the address carries the file size, so the picture behind it never changes
    pub keep: bool,
    pub body: Vec<u8>,
}
fn resp(status: u16, kind: &'static str, body: Vec<u8>) -> Resp {
    Resp { status, kind, range: None, keep: false, body }
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                o.push(v);
                i += 3;
                continue;
            }
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).to_string()
}

pub fn serve(core: &Core, path: &str, range: Option<&str>) -> Resp {
    let path = path.split('?').next().unwrap_or("/");
    if path == "/" || path == "/index.html" {
        #[cfg(feature = "dev")]
        if let Some(b) = std::env::var_os("WAZN_PAGE").and_then(|p| std::fs::read(p).ok()) {
            return resp(200, "text/html; charset=utf-8", b);
        }
        return resp(200, "text/html; charset=utf-8", PAGE.as_bytes().to_vec());
    }
    let cfg = core.config().clips.clone();
    if let Some(n) = path.strip_prefix("/thumb/") {
        let n = unescape(n);
        if clips::clip_path(&cfg, &n).is_some() {
            if let Ok(b) = std::fs::read(clips::thumb_path(&n)) {
                return Resp { keep: true, ..resp(200, "image/jpeg", b) };
            }
        }
    }
    if let Some(n) = path.strip_prefix("/clip/") {
        if let Some(p) = clips::clip_path(&cfg, &unescape(n)) {
            if let Ok(r) = part(&p, range) {
                return r;
            }
        }
    }
    resp(404, "text/plain", b"not found".to_vec())
}
/// A slice of a video: players ask for "bytes=a-b".
fn part(p: &std::path::Path, range: Option<&str>) -> std::io::Result<Resp> {
    const MOST: u64 = 4 << 20;
    let mut f = std::fs::File::open(p)?;
    let len = f.metadata()?.len();
    let (a, b) = match range.and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.split_once('-')) {
        Some(("", t)) => (len.saturating_sub(t.parse().unwrap_or(0)), len.saturating_sub(1)),
        Some((a, "")) => (a.parse().unwrap_or(0), len.saturating_sub(1)),
        Some((a, b)) => (a.parse().unwrap_or(0), b.parse().unwrap_or(0)),
        None => (0, len.saturating_sub(1)),
    };
    let b = b.min(len.saturating_sub(1)).min(a.saturating_add(MOST - 1));
    if a > b || len == 0 {
        return Ok(Resp { status: 416, kind: "video/mp4", range: Some(format!("bytes */{len}")), keep: false, body: vec![] });
    }
    f.seek(SeekFrom::Start(a))?;
    let mut body = vec![0; (b - a + 1) as usize];
    f.read_exact(&mut body)?;
    Ok(Resp { status: 206, kind: "video/mp4", range: Some(format!("bytes {a}-{b}/{len}")), keep: false, body })
}

pub fn cache(keep: bool) -> &'static str {
    if keep { "private, max-age=604800" } else { "no-store" }
}

/// Same page over a loopback address, protected by a random key.
pub struct Local {
    pub url: String,
    subs: Arc<Mutex<Vec<Sender<String>>>>,
}
impl Local {
    pub fn start(core: Arc<Core>, port: u16, key: String) -> std::io::Result<Local> {
        let l = TcpListener::bind(("127.0.0.1", port))?;
        let url = format!("http://127.0.0.1:{}/?k={key}", l.local_addr()?.port());
        let subs: Arc<Mutex<Vec<Sender<String>>>> = Default::default();
        let s2 = subs.clone();
        let open = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (core, key, subs, open) = (core.clone(), key.clone(), s2.clone(), open.clone());
                std::thread::spawn(move || {
                    let _ = one(c, core, key, subs, open);
                });
            }
        });
        Ok(Local { url, subs })
    }
    pub fn send(&self, js: &str) {
        self.subs.lock().unwrap().retain(|s| s.send(js.to_string()).is_ok());
    }
}
fn one(mut c: TcpStream, core: Arc<Core>, key: String, subs: Arc<Mutex<Vec<Sender<String>>>>, open: Arc<AtomicUsize>) -> std::io::Result<()> {
    let mut r = BufReader::new(c.try_clone()?);
    let mut first = String::new();
    r.read_line(&mut first)?;
    let mut it = first.split_whitespace();
    let (method, path) = (it.next().unwrap_or("").to_string(), it.next().unwrap_or("/").to_string());
    let (mut len, mut range, mut cookie, mut host) = (0usize, None, String::new(), String::new());
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let v = v.trim().to_string();
            match k.to_lowercase().as_str() {
                "content-length" => len = v.parse().unwrap_or(0),
                "range" => range = Some(v),
                "cookie" => cookie = v,
                "host" => host = v,
                _ => {}
            }
        }
    }
    let allowed = host.starts_with("127.0.0.1") && (path.contains(&format!("k={key}")) || cookie.split(';').any(|c| c.trim() == format!("k={key}")));
    if !allowed {
        return c.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    if method == "POST" {
        let mut b = vec![0; len.min(4 << 20)];
        r.read_exact(&mut b)?;
        core.handle(&String::from_utf8_lossy(&b));
        return c.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
    }
    if path.starts_with("/events") {
        let (tx, rx) = channel();
        subs.lock().unwrap().push(tx);
        open.fetch_add(1, Relaxed);
        core.visible.store(true, Relaxed);
        let mut go = || -> std::io::Result<()> {
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n")?;
            loop {
                match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                    Ok(s) => c.write_all(format!("data: {s}\n\n").as_bytes())?,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => c.write_all(b": still here\n\n")?,
                    Err(_) => return Ok(()),
                }
            }
        };
        let _ = go();
        if open.fetch_sub(1, Relaxed) == 1 {
            core.visible.store(false, Relaxed);
        }
        return Ok(());
    }
    let a = serve(&core, &path, range.as_deref());
    let extra = a.range.map(|r| format!("Content-Range: {r}\r\nAccept-Ranges: bytes\r\n")).unwrap_or_default();
    let head = format!("HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\n{extra}Set-Cookie: k={key}; HttpOnly; SameSite=Strict; Path=/\r\nCache-Control: {}\r\nConnection: close\r\n\r\n", a.status, a.kind, a.body.len(), cache(a.keep));
    c.write_all(head.as_bytes())?;
    c.write_all(&a.body)
}

/// Opens the local page in an app-like window of Edge (part of Windows), or the default browser.
pub fn open_page(core: &Core, url: &str) {
    if !crate::win::sys::open_with("msedge.exe", &format!("--app={url}")) {
        crate::win::sys::open(url);
    }
    core.log("WebView2 is missing, the window runs in the browser".into());
}

