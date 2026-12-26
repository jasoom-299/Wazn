//! Facts about running programs: path, nice name, icon, parent, foreground window.
use base64::Engine;
use std::collections::HashMap;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn path(pid: u32) -> Option<String> {
    #[cfg(feature = "dev")]
    if let Some(f) = super::fake::path(pid) {
        return Some(f.0.into());
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = vec![0u16; 1024];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}
/// pid -> (parent pid, exe name)
pub fn table() -> HashMap<u32, (u32, String)> {
    let mut m = HashMap::new();
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return m };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(s, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            m.insert(e.th32ProcessID, (e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
            ok = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    m
}

pub fn description(path: &str) -> Option<String> {
    unsafe {
        let p = HSTRING::from(path);
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as *mut _).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(b.as_ptr() as *const _, w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len).as_bool() || len < 4 {
            return None;
        }
        let t = std::slice::from_raw_parts(ptr as *const u16, 2);
        let key = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", t[0], t[1]));
        if !VerQueryValueW(b.as_ptr() as *const _, &key, &mut ptr, &mut len).as_bool() || len < 2 {
            return None;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr as *const u16, len as usize));
        let s = s.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string();
        (!s.is_empty() && s.len() < 60).then_some(s)
    }
}

/// The program's icon as a small PNG data address.
pub fn icon(path: &str) -> Option<String> {
    unsafe {
        let mut fi = SHFILEINFOW::default();
        let r = SHGetFileInfoW(&HSTRING::from(path), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut fi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON);
        if r == 0 || fi.hIcon.is_invalid() {
            return None;
        }
        let mut ii = ICONINFO::default();
        let got = GetIconInfo(fi.hIcon, &mut ii);
        let out = got.ok().and_then(|_| {
            let mut bm = BITMAP::default();
            GetObjectW(ii.hbmColor.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
            let (w, h) = (bm.bmWidth, bm.bmHeight);
            if w <= 0 || h <= 0 || w > 256 {
                return None;
            }
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut px = vec![0u8; (w * h * 4) as usize];
            let dc = GetDC(None);
            let n = GetDIBits(dc, ii.hbmColor, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            if n == 0 {
                return None;
            }
            let no_alpha = px.chunks(4).all(|p| p[3] == 0);
            for p in px.chunks_mut(4) {
                p.swap(0, 2);
                if no_alpha {
                    p[3] = 255;
                }
            }
            let mut png = vec![];
            {
                let mut e = png::Encoder::new(&mut png, w as u32, h as u32);
                e.set_color(png::ColorType::Rgba);
                e.set_depth(png::BitDepth::Eight);
                e.write_header().ok()?.write_image_data(&px).ok()?;
            }
            Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
        });
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor.into());
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask.into());
        }
        let _ = DestroyIcon(fi.hIcon);
        out
    }
}

/// How closely is this window being watched: 0 minimised, 1 on screen, 2 in front (or not our own).
pub fn look(hwnd: isize) -> u8 {
    if hwnd == 0 {
        return 2;
    }
    let h = HWND(hwnd as *mut std::ffi::c_void);
    unsafe {
        if IsIconic(h).as_bool() {
            0
        } else if GetForegroundWindow() == h {
            2
        } else {
            1
        }
    }
}

/// (pid of the window in front, whether it fills its screen)
pub fn foreground() -> (u32, bool) {
    unsafe {
        let w = GetForegroundWindow();
        if w.is_invalid() {
            return (0, false);
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        let mut r = RECT::default();
        let _ = GetWindowRect(w, &mut r);
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let full = GetMonitorInfoW(m, &mut mi).as_bool() && r.left <= mi.rcMonitor.left && r.top <= mi.rcMonitor.top && r.right >= mi.rcMonitor.right && r.bottom >= mi.rcMonitor.bottom;
        (pid, full)
    }
}

/// The part of the screen at this point that the taskbar leaves free, and whether it is the main one.
pub fn work_area(x: i32, y: i32) -> Option<(i32, i32, i32, i32, bool)> {
    unsafe {
        let m = MonitorFromPoint(POINT { x: x + 1, y: y + 1 }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let r = GetMonitorInfoW(m, &mut mi).as_bool().then_some(mi.rcWork)?;
        Some((r.left, r.top, r.right - r.left, r.bottom - r.top, mi.dwFlags & 1 != 0))
    }
}

#[derive(Clone, Debug, serde::Serialize, PartialEq)]
pub struct Screen {
    pub adapter: u32,
    pub output: u32,
    pub w: u32,
    pub h: u32,
    pub hz: u32,
    pub main: bool,
    /// nvidia | amd | intel | other
    pub gpu: String,
    pub gpu_name: String,
}
/// Screens numbered the way the capture filter numbers them, with the graphics card each hangs on.
pub fn screens() -> Vec<Screen> {
    let mut v = vec![];
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return v };
        let mut a = 0;
        while let Ok(ad) = f.EnumAdapters1(a) {
            let d = ad.GetDesc1().unwrap_or_default();
            let gpu = match d.VendorId {
                0x10DE => "nvidia",
                0x1002 | 0x1022 => "amd",
                0x8086 => "intel",
                _ => "other",
            };
            let end = d.Description.iter().position(|c| *c == 0).unwrap_or(0);
            let gpu_name = String::from_utf16_lossy(&d.Description[..end]);
            let mut o = 0;
            while let Ok(out) = ad.EnumOutputs(o) {
                if let Ok(od) = out.GetDesc() {
                    let r = od.DesktopCoordinates;
                    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
                    let ok = EnumDisplaySettingsW(PCWSTR(od.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() && dm.dmPelsWidth > 0;
                    v.push(Screen {
                        adapter: a,
                        output: o,
                        w: if ok { dm.dmPelsWidth } else { (r.right - r.left) as u32 },
                        h: if ok { dm.dmPelsHeight } else { (r.bottom - r.top) as u32 },
                        hz: if ok && dm.dmDisplayFrequency > 1 { dm.dmDisplayFrequency } else { 60 },
                        main: r.left == 0 && r.top == 0,
                        gpu: gpu.into(),
                        gpu_name: gpu_name.clone(),
                    });
                }
                o += 1;
            }
            a += 1;
        }
    }
    v
}
