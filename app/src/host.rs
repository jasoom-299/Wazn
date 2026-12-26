//! The window and the tray icon. The window only exists while it is open: closing it to the tray
//! frees all the memory the page used.
use crate::config::Place;
use crate::core::{Core, Ui};
use crate::web;
use std::borrow::Cow;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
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

/// The tray icon with a red mark while the microphone is muted.
fn rgba_muted() -> (Vec<u8>, u32, u32) {
    let (mut p, w, h) = rgba();
    let (cx, cy, r) = (w as f32 * 0.70, h as f32 * 0.70, w as f32 * 0.30);
    for (i, q) in p.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % w) as f32 + 0.5 - cx, (i as u32 / w) as f32 + 0.5 - cy);
        let d = (x * x + y * y).sqrt();
        // a clear ring around it, then the disc, then a white bar across
        let hole = (r + 4.5 - d).clamp(0.0, 1.0);
        q[3] = (q[3] as f32 * (1.0 - hole)) as u8;
        let disc = (r + 0.5 - d).clamp(0.0, 1.0);
        if disc > 0.0 {
            let along = (x + y) * std::f32::consts::FRAC_1_SQRT_2;
            let across = (x - y) * std::f32::consts::FRAC_1_SQRT_2;
            let bar = (r * 0.16 + 0.5 - across.abs()).clamp(0.0, 1.0) * (r * 0.58 + 0.5 - along.abs()).clamp(0.0, 1.0);
            for (k, c) in [232.0f32, 69.0, 69.0].into_iter().enumerate() {
                q[k] = (c + (255.0 - c) * bar) as u8;
            }
            q[3] = (disc * 255.0) as u8;
        }
    }
    (p, w, h)
}

/// A screen without its taskbar, in real pixels.
#[derive(Clone, Copy, Debug)]
struct Area {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scale: f32,
    main: bool,
}
/// Where to open the window: where it was, as long as that is still on a screen, and never larger
/// than the screen. The buttons at the bottom must not end up under the taskbar.
fn fit(p: Place, areas: &[Area]) -> Place {
    let Some(main) = areas.iter().find(|a| a.main).or(areas.first()) else { return Place { w: 1200, h: 780, ..Default::default() } };
    let shared = |a: &Area| {
        let w = (p.x + p.w as i32).min(a.x + a.w) - p.x.max(a.x);
        let h = (p.y + p.h as i32).min(a.y + a.h) - p.y.max(a.y);
        w.max(0) as i64 * h.max(0) as i64
    };
    let home = areas.iter().max_by_key(|a| shared(a)).filter(|a| p.w > 0 && shared(a) > 20_000);
    let a = home.unwrap_or(main);
    let title = (40.0 * a.scale) as i32;
    let (w, h) = if p.w > 0 { (p.w as i32, p.h as i32) } else { ((1240.0 * a.scale) as i32, (800.0 * a.scale) as i32) };
    let (w, h) = (w.min(a.w - 16), h.min(a.h - title - 8));
    let (x, y) = match home {
        Some(_) => (p.x.min(a.x + a.w - w - 8).max(a.x), p.y.min(a.y + a.h - h - title).max(a.y)),
        None => (a.x + (a.w - w) / 2, a.y + (a.h - h - title) / 2),
    };
    Place { x, y, w: w as u32, h: h as u32, max: p.max }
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

/// The page's own background, so that title bar and page are one surface.
const DARK: u32 = 0x141A23;
const LIGHT: u32 = 0xE4E9EE;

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
            crate::win::sys::dark_title(w.hwnd(), d, if d { DARK } else { LIGHT });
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
        let areas: Vec<Area> = t
            .available_monitors()
            .map(|m| {
                let (p, s) = (m.position(), m.size());
                let (x, y, w, h, main) = crate::win::proc::work_area(p.x, p.y).unwrap_or((p.x, p.y, s.width as i32, s.height as i32, false));
                Area { x, y, w, h, scale: m.scale_factor() as f32, main }
            })
            .collect();
        let at = fit(self.core.config().window, &areas);
        let win = WindowBuilder::new()
            .with_title("Wazn")
            .with_position(PhysicalPosition::new(at.x, at.y))
            .with_inner_size(PhysicalSize::new(at.w, at.h))
            .with_maximized(at.max)
            .with_min_inner_size(LogicalSize::new(820.0, 520.0))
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
        let c = if dark(&self.core) { DARK } else { LIGHT };
        let bg = ((c >> 16) as u8, (c >> 8) as u8, c as u8, 255);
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
        if let Some(w) = self.win.as_ref().filter(|w| !w.is_minimized()) {
            let (max, size, at) = (w.is_maximized(), w.inner_size(), w.outer_position().unwrap_or_default());
            self.core.change(false, |c| {
                if !max {
                    c.window = Place { x: at.x, y: at.y, w: size.width, h: size.height, max };
                }
                c.window.max = max;
            });
        }
        self.view = None;
        self.win = None;
        self.core.window_closed();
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
        let (b, w, h) = if c.mic.mute { rgba_muted() } else { rgba() };
        let icon = tray_icon::Icon::from_rgba(b, w, h).ok();
        if let Some(tr) = &self.tray {
            let _ = tr.set_icon(icon);
            tr.set_menu(Some(Box::new(m)));
            let _ = tr.set_tooltip(Some(tip));
            return;
        }
        let mut tb = TrayIconBuilder::new().with_menu(Box::new(m)).with_menu_on_left_click(false).with_tooltip(tip);
        if let Some(i) = icon {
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

#[cfg(test)]
mod tests {
    use super::*;
    fn area(w: i32, h: i32, scale: f32) -> Area {
        Area { x: 0, y: 0, w, h, scale, main: true }
    }
    #[test]
    fn the_window_fits_every_screen() {
        // a laptop with 1920x1080 at 150 %: 1200x780 used to reach under the taskbar
        let a = area(1920, 1008, 1.5);
        let p = fit(Place::default(), &[a]);
        assert!(p.x >= 0 && p.y >= 0 && p.h as i32 + 60 + p.y <= 1008 && p.w as i32 + p.x <= 1920, "{p:?}");
        let p = fit(Place::default(), &[area(1366, 728, 1.0)]);
        assert!(p.h <= 688 && p.w == 1240, "{p:?}");
        // it comes back where it was
        let was = Place { x: 300, y: 200, w: 1000, h: 700, max: false };
        assert_eq!(fit(was, &[area(2560, 1400, 1.0)]), was);
        // the second screen is gone: back to the first one
        let p = fit(Place { x: 3000, y: 100, ..was }, &[area(1920, 1040, 1.0)]);
        assert!(p.x + 1000 <= 1920 && p.w == 1000, "{p:?}");
        // half outside: pushed back in
        let p = fit(Place { x: 1500, y: 700, ..was }, &[area(1920, 1040, 1.0)]);
        assert!(p.x + 1000 <= 1920 && p.y + 740 <= 1040, "{p:?}");
    }
    #[test]
    fn the_muted_icon_differs() {
        let (a, w, h) = rgba();
        let (b, _, _) = rgba_muted();
        assert_eq!((a.len(), b.len()), ((w * h * 4) as usize, (w * h * 4) as usize));
        assert!(a.iter().zip(&b).filter(|(x, y)| x != y).count() > 500);
    }
}
