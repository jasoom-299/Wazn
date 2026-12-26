//! Global shortcuts, and the "Windows is shutting down" message.
use crate::core::Core;
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static CORE: OnceLock<Arc<Core>> = OnceLock::new();
const UPDATE: u32 = WM_APP + 1;
pub const SHOW: u32 = WM_APP + 2;
pub const QUIT: u32 = WM_APP + 3;

/// "Ctrl+Alt+F8" -> modifiers and key code
pub fn parse(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut m = HOT_KEY_MODIFIERS(0);
    let mut key = None;
    for p in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match p.to_lowercase().as_str() {
            "ctrl" => m |= MOD_CONTROL,
            "alt" => m |= MOD_ALT,
            "shift" => m |= MOD_SHIFT,
            "win" => m |= MOD_WIN,
            k => key = Some(vk(k)?),
        }
    }
    let k = key?;
    // a lone letter or digit would stop working everywhere else
    let typing = (0x30..=0x5A).contains(&k) || (0x20..=0x2F).contains(&k) && k != 0x2D || (0xBA..=0xDF).contains(&k);
    if typing && m.0 & (MOD_CONTROL | MOD_ALT | MOD_WIN).0 == 0 {
        return None;
    }
    Some((m, k))
}
fn vk(k: &str) -> Option<u32> {
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x6F + n);
        }
    }
    if let Some(n) = k.strip_prefix("num").and_then(|n| n.parse::<u32>().ok()) {
        if n < 10 {
            return Some(0x60 + n);
        }
    }
    let b = k.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphanumeric() {
        return Some(b[0].to_ascii_uppercase() as u32);
    }
    Some(match k {
        "insert" => 0x2D,
        "delete" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "space" => 0x20,
        "pause" => 0x13,
        "scrolllock" => 0x91,
        "printscreen" => 0x2C,
        "num*" => 0x6A,
        "numplus" => 0x6B,
        "num-" => 0x6D,
        "num." => 0x6E,
        "num/" => 0x6F,
        "`" => 0xC0,
        "-" => 0xBD,
        "=" => 0xBB,
        "[" => 0xDB,
        "]" => 0xDD,
        "\\" => 0xDC,
        ";" => 0xBA,
        "'" => 0xDE,
        "," => 0xBC,
        "." => 0xBE,
        "/" => 0xBF,
        _ => return None,
    })
}

pub struct Hotkeys {
    hwnd: isize,
    map: Arc<Mutex<BTreeMap<String, String>>>,
}
impl Hotkeys {
    pub fn update(&self, m: &BTreeMap<String, String>) {
        *self.map.lock().unwrap() = m.clone();
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), UPDATE, WPARAM(0), LPARAM(0));
        }
    }
    /// None while the person is recording a new shortcut in the settings
    pub fn pause(&self) {
        self.update(&BTreeMap::new());
    }
}

unsafe extern "system" fn proc_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if w.0 != 0 {
                if let Some(c) = CORE.get() {
                    c.shutdown();
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

pub fn spawn(core: Arc<Core>) -> Hotkeys {
    let _ = CORE.set(core.clone());
    let map: Arc<Mutex<BTreeMap<String, String>>> = Default::default();
    let m2 = map.clone();
    let (tx, rx): (Sender<isize>, _) = channel();
    std::thread::Builder::new()
        .name("keys".into())
        .spawn(move || unsafe {
            let inst = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW { lpfnWndProc: Some(proc_), hInstance: inst.into(), lpszClassName: w!("WaznHidden"), ..Default::default() };
            RegisterClassW(&wc);
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("WaznHidden"), w!("Wazn"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(inst.into()), None).unwrap_or_default();
            let _ = tx.send(h.0 as isize);
            let mut ids: Vec<String> = vec![];
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                match msg.message {
                    UPDATE => {
                        for i in 0..ids.len() {
                            let _ = UnregisterHotKey(Some(h), i as i32 + 1);
                        }
                        ids.clear();
                        let mut busy = vec![];
                        for (action, keys) in m2.lock().unwrap().iter() {
                            if keys.is_empty() {
                                continue;
                            }
                            let ok = parse(keys).map(|(m, k)| {
                                // a volume key may be held down, everything else counts once
                                let held = action.ends_with("_up") || action.ends_with("_down");
                                let m = if held { m } else { m | MOD_NOREPEAT };
                                RegisterHotKey(Some(h), ids.len() as i32 + 1, m, k).is_ok()
                            }).unwrap_or(false);
                            if ok {
                                ids.push(action.clone());
                            } else {
                                busy.push(action.clone());
                            }
                        }
                        core.hotkeys_busy(busy);
                    }
                    SHOW => core.action("show"),
                    QUIT => core.ui(crate::core::Ui::Quit),
                    WM_HOTKEY => {
                        if let Some(a) = ids.get(msg.wParam.0.wrapping_sub(1)) {
                            core.action(a);
                        }
                    }
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
        })
        .expect("hotkey thread");
    Hotkeys { hwnd: rx.recv().unwrap_or(0), map }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys() {
        assert_eq!(parse("Alt+F8"), Some((MOD_ALT, 0x77)));
        assert_eq!(parse("Ctrl+Shift+M"), Some((MOD_CONTROL | MOD_SHIFT, 0x4D)));
        assert_eq!(parse("M"), None);
        assert_eq!(parse("F13"), Some((HOT_KEY_MODIFIERS(0), 0x7C)));
        assert_eq!(parse("Alt"), None);
        assert_eq!(parse("Num5"), Some((HOT_KEY_MODIFIERS(0), 0x65)));
    }
}
