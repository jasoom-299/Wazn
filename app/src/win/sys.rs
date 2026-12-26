//! Small Windows services: start with Windows, dialogs, clipboard, recycle bin, sounds.
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn set_startup(on: bool, hidden: bool) {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN, None, KEY_SET_VALUE, &mut k).is_err() {
            return;
        }
        if on {
            let exe = std::env::current_exe().unwrap_or_default();
            let v = HSTRING::from(format!("\"{}\"{}", exe.display(), if hidden { " --hidden" } else { "" }));
            let b = std::slice::from_raw_parts(v.as_ptr() as *const u8, (v.len() + 1) * 2);
            let _ = RegSetValueExW(k, w!("Wazn"), None, REG_SZ, Some(b));
        } else {
            let _ = RegDeleteValueW(k, w!("Wazn"));
        }
        let _ = RegCloseKey(k);
    }
}

pub fn videos_dir() -> PathBuf {
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None)
            .ok()
            .and_then(|p| {
                let s = p.to_string().ok();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            })
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir())
    }
}
/// "2026-12-26 08-41-12"
pub fn stamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

pub fn open(target: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL);
    }
}
pub fn open_with(file: &str, params: &str) -> bool {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(file), &HSTRING::from(params), None, SW_SHOWNORMAL).0 as isize > 32 }
}
pub fn reveal(p: &Path) {
    open_with("explorer.exe", &format!("/select,\"{}\"", p.display()));
}

/// Moves a file to the recycle bin, so a wrong click can be undone.
pub fn recycle(p: &Path) -> bool {
    let mut from: Vec<u16> = p.as_os_str().to_string_lossy().encode_utf16().collect();
    from.extend([0, 0]);
    let mut op = SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: PCWSTR(from.as_ptr()), fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16, ..Default::default() };
    unsafe { SHFileOperationW(&mut op) == 0 && !op.fAnyOperationsAborted.as_bool() }
}

/// Puts the file itself on the clipboard: Ctrl+V in a chat uploads it.
pub fn copy_file(p: &Path) -> bool {
    #[repr(C)]
    struct DropFiles {
        offset: u32,
        x: i32,
        y: i32,
        nc: i32,
        wide: i32,
    }
    let mut name: Vec<u16> = p.as_os_str().to_string_lossy().encode_utf16().collect();
    name.extend([0, 0]);
    let head = std::mem::size_of::<DropFiles>();
    unsafe {
        let Ok(m) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, head + name.len() * 2) else { return false };
        let d = GlobalLock(m) as *mut u8;
        if d.is_null() {
            return false;
        }
        (d as *mut DropFiles).write_unaligned(DropFiles { offset: head as u32, x: 0, y: 0, nc: 0, wide: 1 });
        std::ptr::copy_nonoverlapping(name.as_ptr() as *const u8, d.add(head), name.len() * 2);
        let _ = GlobalUnlock(m);
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(15 /* CF_HDROP */, Some(HANDLE(m.0))).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

fn dialog<R: Send + 'static>(f: impl FnOnce() -> Result<R> + Send + 'static) -> Option<R> {
    // file dialogs need a thread of the old single-threaded kind
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = f().ok();
        CoUninitialize();
        r
    })
    .join()
    .ok()
    .flatten()
}
unsafe fn item_path(i: &IShellItem) -> Result<String> {
    let p = i.GetDisplayName(SIGDN_FILESYSPATH)?;
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const _));
    Ok(s)
}
pub fn pick_folder() -> Option<String> {
    dialog(|| unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        d.Show(None)?;
        item_path(&d.GetResult()?)
    })
}
pub fn pick_file(save: bool) -> Option<String> {
    dialog(move || unsafe {
        let f = [COMDLG_FILTERSPEC { pszName: w!("Wazn"), pszSpec: w!("*.wazn;*.json") }];
        if save {
            let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL)?;
            d.SetFileTypes(&f)?;
            d.SetDefaultExtension(w!("wazn"))?;
            d.SetFileName(w!("wazn-settings"))?;
            d.Show(None)?;
            item_path(&d.GetResult()?)
        } else {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
            d.SetFileTypes(&f)?;
            d.Show(None)?;
            item_path(&d.GetResult()?)
        }
    })
}

/// One or more sounds for the sound board. Videos are welcome too, their sound is used.
pub fn pick_sounds() -> Vec<String> {
    dialog(|| unsafe {
        let f = [COMDLG_FILTERSPEC { pszName: w!("Audio"), pszSpec: w!("*.mp3;*.wav;*.ogg;*.opus;*.oga;*.flac;*.m4a;*.aac;*.wma;*.aif;*.aiff;*.mp4;*.mov;*.mkv;*.webm") }];
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        d.SetFileTypes(&f)?;
        d.SetOptions(d.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST)?;
        d.Show(None)?;
        let r = d.GetResults()?;
        (0..r.GetCount()?.min(60)).map(|i| item_path(&r.GetItemAt(i)?)).collect::<Result<Vec<_>>>()
    })
    .unwrap_or_default()
}

/// Child programs end together with us, even after a crash.
pub fn die_with_us(c: &std::process::Child) {
    use std::sync::OnceLock;
    static JOB: OnceLock<isize> = OnceLock::new();
    unsafe {
        let j = *JOB.get_or_init(|| {
            let Ok(j) = CreateJobObjectW(None, None) else { return 0 };
            let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(j, JobObjectExtendedLimitInformation, &i as *const _ as *const _, std::mem::size_of_val(&i) as u32);
            j.0 as isize
        });
        if j != 0 {
            let _ = AssignProcessToJobObject(HANDLE(j as *mut _), HANDLE(c.as_raw_handle()));
        }
    }
}

fn tone(notes: &[(f32, f32)]) -> Vec<u8> {
    let sr = 44_100u32;
    let mut pcm: Vec<i16> = vec![];
    for (f, secs) in notes {
        let n = (sr as f32 * secs) as usize;
        for i in 0..n {
            let t = i as f32 / sr as f32;
            let env = (t / 0.004).min(1.0) * (-(t * 14.0)).exp();
            let w = 2.0 * std::f32::consts::PI * f * t;
            pcm.push(((w.sin() + 0.25 * (2.0 * w).sin()) * env * 7000.0) as i16);
        }
    }
    let len = pcm.len() as u32 * 2;
    let mut b = vec![];
    b.extend(b"RIFF");
    b.extend((36 + len).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(sr.to_le_bytes());
    b.extend((sr * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(len.to_le_bytes());
    for s in pcm {
        b.extend(s.to_le_bytes());
    }
    b
}
#[derive(Clone, Copy)]
pub enum Chime {
    Good,
    Bad,
    On,
    Off,
}
pub fn chime(c: Chime) {
    use std::sync::OnceLock;
    static S: OnceLock<[Vec<u8>; 4]> = OnceLock::new();
    let s = S.get_or_init(|| [tone(&[(660.0, 0.09), (990.0, 0.28)]), tone(&[(330.0, 0.12), (247.0, 0.28)]), tone(&[(740.0, 0.18)]), tone(&[(440.0, 0.18)])]);
    let b = &s[match c {
        Chime::Good => 0,
        Chime::Bad => 1,
        Chime::On => 2,
        Chime::Off => 3,
    }];
    unsafe {
        let _ = PlaySoundW(PCWSTR(b.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

pub fn dark_title(hwnd: isize, dark: bool, rgb: u32) {
    use windows::Win32::Graphics::Dwm::*;
    unsafe {
        let v: i32 = dark as i32;
        let h = HWND(hwnd as *mut _);
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &v as *const _ as *const _, 4);
        let c: u32 = ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | (rgb >> 16);
        let _ = DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, &c as *const _ as *const _, 4);
    }
}
pub fn apps_use_dark() -> bool {
    let mut v = 1u32;
    let mut n = 4u32;
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n));
    }
    v == 0
}
