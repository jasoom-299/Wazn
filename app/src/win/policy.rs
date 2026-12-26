//! Per-program output device: the same setting as Windows' own "App volume and device preferences".
//! Windows has no public API for it; the interface layout below is the one documented by the
//! open-source EarTrumpet project (MIT).
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::System::LibraryLoader::*;

const NEW: GUID = GUID::from_u128(0xab3d4648_e242_459f_b02f_541c70306324);
const OLD: GUID = GUID::from_u128(0x2a59116d_6c4f_45e0_a74f_707e3fef9258);
const FIRST: usize = 6 + 19; // IInspectable, then 19 methods we do not use

pub struct Policy(*mut c_void);

type SetFn = unsafe extern "system" fn(*mut c_void, u32, i32, i32, *mut c_void) -> HRESULT;
type ClearFn = unsafe extern "system" fn(*mut c_void) -> HRESULT;
type RoFn = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;

impl Policy {
    pub fn new() -> Option<Policy> {
        #[cfg(feature = "dev")]
        if super::fake::enabled() {
            return Some(Policy(std::ptr::null_mut()));
        }
        unsafe {
            let lib = LoadLibraryW(w!("combase.dll")).ok()?;
            let f = GetProcAddress(lib, s!("RoGetActivationFactory"))?;
            let ro: RoFn = std::mem::transmute(f);
            let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
            for iid in [NEW, OLD] {
                let mut p = std::ptr::null_mut();
                if ro(std::mem::transmute_copy(&class), &iid, &mut p).is_ok() && !p.is_null() {
                    return Some(Policy(p));
                }
            }
            None
        }
    }
    unsafe fn slot(&self, i: usize) -> *const c_void {
        let vt = *(self.0 as *const *const *const c_void);
        *vt.add(FIRST + i)
    }
    /// `device`: an output's id, or None to follow the Windows default again.
    pub fn set(&self, pid: u32, device: Option<&str>) -> Result<()> {
        #[cfg(feature = "dev")]
        if self.0.is_null() {
            super::fake::park(pid, device.is_some());
            return Ok(());
        }
        unsafe {
            let f: SetFn = std::mem::transmute(self.slot(0));
            let h = match device {
                Some(d) => HSTRING::from(format!("\\\\?\\SWD#MMDEVAPI#{d}#{{e6327cad-dcec-4949-ae8a-991e976a79d2}}")),
                None => HSTRING::new(),
            };
            // console and multimedia roles, as the Windows settings page does
            f(self.0, pid, 0, 0, std::mem::transmute_copy(&h)).ok()?;
            f(self.0, pid, 0, 1, std::mem::transmute_copy(&h)).ok()
        }
    }
    pub fn clear_all(&self) -> Result<()> {
        #[cfg(feature = "dev")]
        if self.0.is_null() {
            return Ok(());
        }
        unsafe {
            let f: ClearFn = std::mem::transmute(self.slot(2));
            f(self.0).ok()
        }
    }
}
impl Drop for Policy {
    fn drop(&mut self) {
        if self.0.is_null() {
            return;
        }
        unsafe {
            let vt = *(self.0 as *const *const *const c_void);
            let rel: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vt.add(2));
            rel(self.0);
        }
    }
}
