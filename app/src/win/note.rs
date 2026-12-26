//! A small note at the top of the screen when a shortcut did something, so that nobody has to leave
//! the game to see it. It never takes the keyboard or the mouse, and screen recordings leave it out.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Good,
    Bad,
    Info,
}
#[derive(Clone, Debug)]
pub struct Note {
    pub text: String,
    pub rtl: bool,
    pub mark: Mark,
    /// a level, 0..1
    pub bar: Option<f32>,
}

const STAY: Duration = Duration::from_millis(1500);
const FADE: Duration = Duration::from_millis(180);

pub fn show(n: Note) {
    static TX: OnceLock<Mutex<Sender<Note>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("notes".into()).spawn(move || run(rx));
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap().send(n);
}

unsafe extern "system" fn proc_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

fn run(rx: Receiver<Note>) {
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(proc_), hInstance: inst.into(), lpszClassName: w!("WaznNote"), ..Default::default() };
        RegisterClassW(&wc);
        while let Ok(mut n) = rx.recv() {
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            // it only exists while there is something to say
            let Ok(h) = CreateWindowExW(ex, w!("WaznNote"), w!("Wazn"), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None) else { continue };
            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
            let mut pic = paint(&n);
            place(h, &pic, 255);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let mut born = Instant::now();
            loop {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, Some(h), 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                let age = born.elapsed();
                if age >= STAY + FADE {
                    break;
                }
                let step = if age < STAY { STAY - age } else { Duration::from_millis(16) };
                match rx.recv_timeout(step.min(Duration::from_millis(200))) {
                    Ok(x) => {
                        // the newest note takes the place of the last one
                        n = x;
                        while let Ok(x) = rx.try_recv() {
                            n = x;
                        }
                        pic = paint(&n);
                        born = Instant::now();
                        place(h, &pic, 255);
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        let age = born.elapsed();
                        if age > STAY {
                            let a = 1.0 - (age - STAY).as_secs_f32() / FADE.as_secs_f32();
                            place(h, &pic, (a.clamp(0.0, 1.0) * 255.0) as u8);
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = DestroyWindow(h);
        }
    }
}

struct Picture {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    w: i32,
    h: i32,
    scale: f32,
}
impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// How much of the pixel (x, y) lies inside a rounded box.
fn inside(x: f32, y: f32, b: (f32, f32, f32, f32), r: f32) -> f32 {
    let (cx, cy) = ((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
    let (hx, hy) = ((b.2 - b.0) / 2.0 - r, (b.3 - b.1) / 2.0 - r);
    let (qx, qy) = ((x - cx).abs() - hx, (y - cy).abs() - hy);
    let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
    (0.5 - d).clamp(0.0, 1.0)
}

unsafe fn paint(n: &Note) -> Picture {
    let screen = GetDC(None);
    let scale = (GetDeviceCaps(Some(screen), LOGPIXELSY) as f32 / 96.0).clamp(1.0, 4.0);
    let px = |v: f32| (v * scale).round();
    let dc = CreateCompatibleDC(Some(screen));
    let font = CreateFontW(
        -(px(17.0) as i32), 0, 0, 0, FW_SEMIBOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        ANTIALIASED_QUALITY, (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32, w!("Segoe UI"),
    );
    let f0 = SelectObject(dc, font.into());
    let mut text: Vec<u16> = n.text.encode_utf16().take(80).collect();
    let flags = DT_SINGLELINE | DT_NOPREFIX | if n.rtl { DT_RTLREADING } else { DRAW_TEXT_FORMAT(0) };
    let mut r = RECT::default();
    DrawTextW(dc, &mut text, &mut r, flags | DT_CALCRECT);
    let (pad, dot, gap) = (px(18.0), px(9.0), px(11.0));
    let (tw, th) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
    let w = (pad * 2.0 + dot + gap + tw).max(if n.bar.is_some() { px(190.0) } else { 0.0 }).ceil();
    let h = (th + px(20.0) + if n.bar.is_some() { px(13.0) } else { 0.0 }).ceil();
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
    let old = SelectObject(dc, bmp.into());
    if !bits.is_null() {
        // white words on black: their brightness is how much of each pixel they cover
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0xFFFFFF));
        let mut t = if n.rtl {
            RECT { left: pad as i32, top: px(10.0) as i32, right: (w - pad - dot - gap) as i32, bottom: (px(10.0) + th) as i32 }
        } else {
            RECT { left: (pad + dot + gap) as i32, top: px(10.0) as i32, right: (w - pad) as i32, bottom: (px(10.0) + th) as i32 }
        };
        DrawTextW(dc, &mut text, &mut t, flags | if n.rtl { DT_RIGHT } else { DT_LEFT });
        let _ = GdiFlush();
        let col: [f32; 3] = match n.mark {
            Mark::Good => [63.0, 203.0, 143.0],
            Mark::Bad => [255.0, 107.0, 107.0],
            Mark::Info => [74.0, 168.0, 245.0],
        };
        let mid = px(10.0) + th / 2.0;
        let dx = if n.rtl { w - pad - dot } else { pad };
        let dots = (dx, mid - dot / 2.0, dx + dot, mid + dot / 2.0);
        let by = h - px(15.0);
        let track = (pad, by, w - pad, by + px(5.0));
        let len = (w - pad * 2.0) * n.bar.unwrap_or(0.0).clamp(0.0, 1.0);
        let full = if n.rtl { (w - pad - len, by, w - pad, by + px(5.0)) } else { (pad, by, pad + len, by + px(5.0)) };
        let p = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h) as usize * 4);
        for (i, q) in p.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i % w as usize) as f32 + 0.5, (i / w as usize) as f32 + 0.5);
            let words = q[1] as f32 / 255.0;
            let mut c = [18.0f32, 23.0, 31.0];
            let mut over = |k: f32, to: [f32; 3]| {
                for j in 0..3 {
                    c[j] += (to[j] - c[j]) * k;
                }
            };
            over(inside(x, y, dots, dot / 2.0), col);
            if n.bar.is_some() {
                over(inside(x, y, track, px(2.5)), [52.0, 64.0, 82.0]);
                if len >= px(5.0) {
                    over(inside(x, y, full, px(2.5)), col);
                }
            }
            over(words, [240.0, 244.0, 248.0]);
            let a = inside(x, y, (0.0, 0.0, w, h), px(12.0)) * 0.95;
            // Windows wants the colours already multiplied, blue first
            *q.first_chunk_mut::<4>().unwrap() = [(c[2] * a) as u8, (c[1] * a) as u8, (c[0] * a) as u8, (a * 255.0) as u8];
        }
    }
    SelectObject(dc, f0);
    let _ = DeleteObject(font.into());
    ReleaseDC(None, screen);
    Picture { dc, bmp, old, w: w as i32, h: h as i32, scale }
}

unsafe fn place(h: HWND, p: &Picture, alpha: u8) {
    // the screen where the game is
    let m = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(m, &mut mi);
    let at = POINT { x: (mi.rcMonitor.left + mi.rcMonitor.right - p.w) / 2, y: mi.rcMonitor.top + (44.0 * p.scale) as i32 };
    let size = SIZE { cx: p.w, cy: p.h };
    let b = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
    let _ = UpdateLayeredWindow(h, None, Some(&at), Some(&size), Some(p.dc), Some(&POINT::default()), COLORREF(0), Some(&b), ULW_ALPHA);
}
