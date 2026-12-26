//! Thin wrappers around the Windows audio API (WASAPI).
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;

pub const RATE: u32 = 48_000;

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Dev {
    pub id: String,
    pub name: String,
    pub default: bool,
}

pub fn com_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}
pub fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn take_pwstr(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}
pub fn dev_id(d: &IMMDevice) -> String {
    unsafe { d.GetId().map(take_pwstr).unwrap_or_default() }
}
fn dev_name(d: &IMMDevice) -> String {
    unsafe {
        d.OpenPropertyStore(STGM_READ)
            .and_then(|s| s.GetValue(&PKEY_Device_FriendlyName))
            .map(|v| {
                // a wide string: type 31, pointer right after the 8-byte header
                let raw = &v as *const _ as *const u8;
                if *(raw as *const u16) != 31 {
                    return String::new();
                }
                let p = PCWSTR(*(raw.add(8) as *const *const u16));
                if p.is_null() { String::new() } else { p.to_string().unwrap_or_default() }
            })
            .unwrap_or_default()
    }
}
pub fn default_id(e: &IMMDeviceEnumerator, flow: EDataFlow) -> String {
    unsafe { e.GetDefaultAudioEndpoint(flow, eConsole).map(|d| dev_id(&d)).unwrap_or_default() }
}
pub fn list(e: &IMMDeviceEnumerator, flow: EDataFlow) -> Vec<Dev> {
    let def = default_id(e, flow);
    let mut out = vec![];
    unsafe {
        if let Ok(c) = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) {
            for i in 0..c.GetCount().unwrap_or(0) {
                if let Ok(d) = c.Item(i) {
                    let id = dev_id(&d);
                    out.push(Dev { default: id == def, name: dev_name(&d), id });
                }
            }
        }
    }
    out
}
pub fn open_id(e: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice> {
    unsafe { e.GetDevice(&HSTRING::from(id)) }
}

/// Windows tells us when a device comes, goes or becomes the default, so nobody has to ask.
#[implement(IMMNotificationClient)]
struct Bell(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Bell_Impl {
    fn ring(&self) -> Result<()> {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
}
impl IMMNotificationClient_Impl for Bell_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.ring()
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.ring()
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.ring()
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        self.ring()
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, k: &PROPERTYKEY) -> Result<()> {
        if *k == PKEY_Device_FriendlyName {
            return self.ring();
        }
        Ok(())
    }
}
/// The flag goes up whenever the list of devices may have changed. None: Windows refused, keep asking.
pub fn device_bell(e: &IMMDeviceEnumerator) -> Option<std::sync::Arc<std::sync::atomic::AtomicBool>> {
    let f = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let c: IMMNotificationClient = Bell(f.clone()).into();
    unsafe { e.RegisterEndpointNotificationCallback(&c).ok()? };
    std::mem::forget(c); // stays registered as long as the program runs
    Some(f)
}

fn format(ch: u16) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 3, // 32-bit float
        nChannels: ch,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4 * ch as u32,
        nBlockAlign: 4 * ch,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}
const CONVERT: u32 = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub struct Capture {
    client: IAudioClient,
    cap: IAudioCaptureClient,
    pub ch: usize,
    zeros: Vec<f32>,
    _ev: Option<Event>,
}
// Free-threaded COM objects, only ever used from one thread at a time.
unsafe impl Send for Capture {}

impl Capture {
    pub fn device(d: &IMMDevice, ch: usize, loopback: bool) -> Result<Capture> {
        #[cfg(feature = "dev")]
        if loopback && super::fake::enabled() {
            return super::fake::loopback();
        }
        unsafe {
            let client: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
            let f = format(ch as u16);
            let flags = CONVERT | if loopback { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, &f, None)?;
            let cap: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Capture { client, cap, ch, zeros: vec![], _ev: None })
        }
    }

    /// Only the sound of one program (and the helpers it started).
    pub fn process(pid: u32) -> Result<Capture> {
        #[cfg(feature = "dev")]
        if pid >= 900_000 {
            return super::fake::capture(pid);
        }
        unsafe {
            let params = AUDIOCLIENT_ACTIVATION_PARAMS {
                ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                    ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                        TargetProcessId: pid,
                        ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                    },
                },
            };
            // PROPVARIANT holding a blob, laid out by hand
            #[repr(C)]
            struct BlobVariant {
                vt: u16,
                r: [u16; 3],
                size: u32,
                data: *const c_void,
            }
            let pv = BlobVariant { vt: 65, r: [0; 3], size: std::mem::size_of_val(&params) as u32, data: &params as *const _ as *const c_void };
            let done = Event(CreateEventW(None, true, false, None)?);
            let handler: IActivateAudioInterfaceCompletionHandler = Done(done.0).into();
            let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&pv as *const _ as *const _), &handler)?;
            if WaitForSingleObject(done.0, 2000) != WAIT_OBJECT_0 {
                // the callback may still fire: leave the event open for it
                std::mem::forget(done);
                return Err(E_FAIL.into());
            }
            let mut hr = HRESULT(0);
            let mut unk: Option<IUnknown> = None;
            op.GetActivateResult(&mut hr, &mut unk)?;
            hr.ok()?;
            let client: IAudioClient = unk.ok_or(Error::from(E_FAIL))?.cast()?;
            let f = format(2);
            let base = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, base | CONVERT, 2_000_000, 0, &f, None)?;
            let ev = Event(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(ev.0)?;
            let cap: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Capture { client, cap, ch: 2, zeros: vec![], _ev: Some(ev) })
        }
    }

    /// Hands over everything that arrived since the last call. An error means the device is gone.
    pub fn drain(&mut self, mut f: impl FnMut(&[f32])) -> Result<()> {
        unsafe {
            loop {
                if self.cap.GetNextPacketSize()? == 0 {
                    return Ok(());
                }
                let mut p: *mut u8 = std::ptr::null_mut();
                let (mut n, mut flags) = (0u32, 0u32);
                self.cap.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
                let len = n as usize * self.ch;
                if n > 0 {
                    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || p.is_null() {
                        if self.zeros.len() < len {
                            self.zeros.resize(len, 0.0);
                        }
                        f(&self.zeros[..len]);
                    } else {
                        f(std::slice::from_raw_parts(p as *const f32, len));
                    }
                }
                self.cap.ReleaseBuffer(n)?;
                if n == 0 {
                    return Ok(());
                }
            }
        }
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(HANDLE);
impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        unsafe { SetEvent(self.0) }
    }
}

pub struct Render {
    client: IAudioClient,
    out: IAudioRenderClient,
    size: u32,
    started: bool,
    /// frames kept waiting inside Windows
    pub target: u32,
}
impl Render {
    pub fn device(d: &IMMDevice, target_ms: u32) -> Result<Render> {
        Ok(Self::with_session(d, target_ms, &GUID::zeroed())?.0)
    }
    pub fn with_session(d: &IMMDevice, target_ms: u32, session: &GUID) -> Result<(Render, ISimpleAudioVolume)> {
        unsafe {
            let client: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
            let f = format(2);
            let session = (*session != GUID::zeroed()).then_some(session as *const GUID);
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, CONVERT, 1_000_000, 0, &f, session)?;
            let size = client.GetBufferSize()?;
            let out: IAudioRenderClient = client.GetService()?;
            // our own entry in the Windows mixer must not weaken the sound a second time
            let v = client.GetService::<ISimpleAudioVolume>()?;
            let _ = v.SetMasterVolume(1.0, std::ptr::null());
            let _ = v.SetMute(false, std::ptr::null());
            Ok((Render { client, out, size, started: false, target: (RATE * target_ms / 1000).min(size) }, v))
        }
    }
    /// How many frames are wanted right now.
    pub fn room(&mut self) -> Result<u32> {
        let waiting = unsafe { self.client.GetCurrentPadding()? };
        if waiting == 0 && self.started && self.target < RATE * 80 / 1000 {
            // ran empty: keep a little more waiting from now on
            self.target += 240;
        }
        Ok(self.target.saturating_sub(waiting))
    }
    pub fn write(&mut self, frames: u32, f: impl FnOnce(&mut [f32])) -> Result<()> {
        if frames == 0 {
            return Ok(());
        }
        let frames = frames.min(self.size);
        unsafe {
            let p = self.out.GetBuffer(frames)?;
            f(std::slice::from_raw_parts_mut(p as *mut f32, frames as usize * 2));
            self.out.ReleaseBuffer(frames, 0)?;
            if !self.started {
                self.client.Start()?;
                self.started = true;
            }
        }
        Ok(())
    }
}
impl Drop for Render {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// Volume of an output device (the "master" fader).
pub fn endpoint_volume(d: &IMMDevice) -> Result<IAudioEndpointVolume> {
    unsafe { d.Activate(CLSCTX_ALL, None) }
}

// ---- per-program sessions ----

pub struct Session {
    pub key: String,
    pub pid: u32,
    pub active: bool,
    pub system: bool,
    pub vol: ISimpleAudioVolume,
    pub meter: Option<IAudioMeterInformation>,
}
pub fn sessions(e: &IMMDeviceEnumerator) -> Vec<Session> {
    let mut out = vec![];
    #[cfg(feature = "dev")]
    out.extend(super::fake::sessions());
    unsafe {
        let Ok(c) = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return out };
        for i in 0..c.GetCount().unwrap_or(0) {
            let Ok(d) = c.Item(i) else { continue };
            let Ok(m) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(en) = m.GetSessionEnumerator() else { continue };
            for k in 0..en.GetCount().unwrap_or(0) {
                let Ok(s) = en.GetSession(k) else { continue };
                let Ok(s2) = s.cast::<IAudioSessionControl2>() else { continue };
                let st = s2.GetState().unwrap_or(AudioSessionStateExpired);
                if st == AudioSessionStateExpired {
                    continue;
                }
                let Ok(vol) = s2.cast::<ISimpleAudioVolume>() else { continue };
                out.push(Session {
                    key: s2.GetSessionInstanceIdentifier().map(take_pwstr).unwrap_or_default(),
                    pid: s2.GetProcessId().unwrap_or(0),
                    active: st == AudioSessionStateActive,
                    system: s2.IsSystemSoundsSession() == S_OK,
                    vol,
                    meter: s2.cast().ok(),
                });
            }
        }
    }
    out
}
