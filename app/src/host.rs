//! The window and the tray icon. The window only exists while it is open: closing it to the tray
//! frees all the memory the page used.
use crate::core::{Core, Ui};
use crate::web;
use std::borrow::Cow;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tao::platform::windows::WindowExtWindows;
use tao::window::{Icon, Window, WindowBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::{WebContext, WebView, WebViewBuilder};

const ICON: &[u8] = include_bytes!("../../assets/icon64.png");

fn rgba() -> (Vec<u8>, u32, u32) {
    let d = png::Decoder::new(ICON);
    let mut r = d.read_info().expect("icon");
    let mut b = vec![0; r.output_buffer_size()];
    let i = r.next_frame(&mut b).expect("icon");
    b.truncate(i.buffer_size());
    (b, i.width, i.height)
}

struct Host {
    core: Arc<Core>,
    ctx: WebContext,
    view: Option<WebView>,
    win: Option<Window>,
    local: Option<web::Local>,
    tray: Option<TrayIcon>,
    no_view: bool,
}

fn dark(core: &Core) -> bool {
    match core.config().general.theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => crate::win::sys::apps_use_dark(),
    }
}

impl Host {
    fn paint_title(&self) {
        if let Some(w) = &self.win {
            let d = dark(&self.core);
            crate::win::sys::dark_title(w.hwnd(), d, if d { 0x1B2430 } else { 0xDDE3E8 });
        }
    }
    fn show(&mut self, t: &EventLoopWindowTarget<Ui>) {
        if let Some(w) = &self.win {
            w.set_minimized(false);
            w.set_visible(true);
            w.set_focus();
            return;
        }
        if self.no_view {
            return self.show_local();
        }
        let (b, w, h) = rgba();
        let win = WindowBuilder::new()
            .with_title("Wazn")
            .with_inner_size(LogicalSize::new(1200.0, 780.0))
            .with_min_inner_size(LogicalSize::new(880.0, 600.0))
            .with_window_icon(Icon::from_rgba(b, w, h).ok())
            .build(t);
        let win = match win {
            Ok(w) => w,
            Err(e) => {
                self.core.log(format!("window: {e}"));
                return;
            }
        };
        let (c1, c2) = (self.core.clone(), self.core.clone());
        let bg = if dark(&self.core) { (0x1B, 0x24, 0x30, 255) } else { (0xDD, 0xE3, 0xE8, 255) };
        let view = WebViewBuilder::new_with_web_context(&mut self.ctx)
            .with_background_color(bg)
            .with_custom_protocol("wazn".into(), move |_id, req| {
                let range = req.headers().get("range").and_then(|r| r.to_str().ok()).map(|s| s.to_string());
                let a = web::serve(&c1, req.uri().path(), range.as_deref());
                let mut r = wry::http::Response::builder().status(a.status).header("Content-Type", a.kind).header("Cache-Control", web::cache(a.keep));
                if let Some(x) = a.range {
                    r = r.header("Content-Range", x).header("Accept-Ranges", "bytes");
                }
                r.body(Cow::from(a.body)).unwrap_or_default()
            })
            .with_ipc_handler(move |m| c2.handle(m.body()))
            // the page never leaves our own address
            .with_navigation_handler(|u| u.starts_with("http://wazn.") || u.starts_with("https://wazn.") || u.starts_with("wazn:") || u == "about:blank")
            .with_devtools(false)
            .with_url("wazn://localhost/")
            .build(&win);
        match view {
            Ok(v) => {
                self.view = Some(v);
                self.core.hwnd.store(win.hwnd() as isize, Relaxed);
                self.win = Some(win);
                self.paint_title();
            }
            Err(e) => {
                self.core.log(format!("webview: {e}"));
                drop(win);
                self.no_view = true;
                self.show_local();
            }
        }
    }
    fn show_local(&mut self) {
        if self.local.is_none() {
            #[cfg(feature = "dev")]
            let port = std::env::var("WAZN_DEV").ok().and_then(|p| p.parse().ok());
            #[cfg(not(feature = "dev"))]
            let port: Option<u16> = None;
            let key = match port {
                Some(_) => "dev".to_string(),
                None => random_key(),
            };
            self.local = web::Local::start(self.core.clone(), port.unwrap_or(0), key).ok();
            if port.is_some() {
                return;
            }
        }
        if let Some(l) = &self.local {
            web::open_page(&self.core, &l.url);
        }
    }
    fn hide(&mut self) {
        self.core.hwnd.store(0, Relaxed);
        self.core.visible.store(false, Relaxed);
        self.core.mic_page.store(false, Relaxed);
        self.core.live.want_wave.store(false, Relaxed);
        self.view = None;
        self.win = None;
        self.core.apps(crate::apps::Cmd::Levels);
    }
    fn js(&self, s: &str) {
        if let Some(v) = &self.view {
            let _ = v.evaluate_script(&format!("W.on({s})"));
        }
        if let Some(l) = &self.local {
            l.send(s);
        }
    }
    fn make_tray(&mut self) {
        let c = self.core.config();
        let ar = c.lang == "ar";
        let t = |a: &'static str, e: &'static str| if ar { a } else { e };
        let share = c.channel("game").map(|g| g.share).unwrap_or(false);
        let m = Menu::new();
        let _ = m.append(&MenuItem::with_id("show", t("افتح وزن", "Open Wazn"), true, None));
        let _ = m.append(&PredefinedMenuItem::separator());
        let _ = m.append(&CheckMenuItem::with_id("mute", t("كتم المايك", "Mute microphone"), true, c.mic.mute, None));
        let _ = m.append(&CheckMenuItem::with_id("share_game", t("ربعي يسمعون اللعبة", "Friends hear the game"), true, share, None));
        let _ = m.append(&MenuItem::with_id("save", t("احفظ لقطة", "Save a clip"), true, None));
        let _ = m.append(&PredefinedMenuItem::separator());
        let _ = m.append(&MenuItem::with_id("quit", t("إغلاق", "Quit"), true, None));
        let tip = if c.mic.mute { t("وزن: المايك مكتوم", "Wazn: microphone muted") } else { "Wazn" };
        if let Some(tr) = &self.tray {
            tr.set_menu(Some(Box::new(m)));
            let _ = tr.set_tooltip(Some(tip));
            return;
        }
        let (b, w, h) = rgba();
        let mut tb = TrayIconBuilder::new().with_menu(Box::new(m)).with_menu_on_left_click(false).with_tooltip(tip);
        if let Ok(i) = tray_icon::Icon::from_rgba(b, w, h) {
            tb = tb.with_icon(i);
        }
        self.tray = tb.build().ok();
    }
}
fn random_key() -> String {
    use std::hash::{BuildHasher, Hasher};
    // the standard library seeds this from the system's random source
    (0..3).map(|_| format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())).collect()
}

pub fn run(core: Arc<Core>, hidden: bool) {
    let el = EventLoopBuilder::<Ui>::with_user_event().build();
    let px = Mutex::new(el.create_proxy());
    core.attach(Box::new(move |u| {
        let _ = px.lock().unwrap().send_event(u);
    }));
    let c = core.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| match e.id().0.as_str() {
        "quit" => c.ui(Ui::Quit),
        a => c.action(a),
    }));
    let c = core.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            c.ui(Ui::Show);
        }
    }));
    let web_dir = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Wazn").join("web");
    let mut h = Host { core: core.clone(), ctx: WebContext::new(Some(web_dir)), view: None, win: None, local: None, tray: None, no_view: cfg!(feature = "dev") };
    el.run(move |ev, target, flow| {
        *flow = ControlFlow::Wait;
        match ev {
            Event::NewEvents(StartCause::Init) => {
                h.make_tray();
                if !hidden {
                    h.show(target);
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if h.core.config().general.close_to_tray {
                    h.hide();
                } else {
                    h.core.ui(Ui::Quit);
                }
            }
            Event::WindowEvent { event: WindowEvent::ThemeChanged(_), .. } => h.paint_title(),
            Event::WindowEvent { event: WindowEvent::Focused(_) | WindowEvent::Resized(_), .. } => {
                // shown again after being minimised: the meters start at once
                if h.win.is_some() {
                    h.core.apps(crate::apps::Cmd::Levels);
                }
            }
            Event::UserEvent(u) => match u {
                Ui::Js(s) => h.js(&s),
                Ui::Show => h.show(target),
                Ui::Hide => h.hide(),
                Ui::Tray => h.make_tray(),
                Ui::Theme => h.paint_title(),
                Ui::Quit => {
                    h.hide();
                    h.tray = None;
                    h.core.shutdown();
                    *flow = ControlFlow::Exit;
                }
            },
            _ => {}
        }
    });
}
