//! نافذة المتصفح: واجهة التابات وشريط العنوان، والتفاعل (ماوس/كيبورد)، والتنقل غير المتزامن.

use crate::css::Color;
use crate::forms;
use crate::layout::{self, Ctl, Layout};
use markup5ever_rcdom::Handle as DomNode;
use crate::net::{self, Fetched};
use crate::page::Page;
use crate::paint::Canvas;
use cosmic_text::{Attrs, Buffer, Color as CColor, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowId};

pub enum UserEvent {
    Loaded { tab: u64, nav: u64, result: Result<Fetched, String> },
    JsNet,
}

// ───────────────────────── الألوان والأبعاد ─────────────────────────

const C_TABBAR: Color = Color::rgb(0xe3, 0xe7, 0xee);
const C_TAB_ACTIVE: Color = Color::rgb(0xff, 0xff, 0xff);
const C_TOOLBAR: Color = Color::rgb(0xff, 0xff, 0xff);
const C_LINE: Color = Color::rgb(0xd3, 0xd8, 0xe2);
const C_ADDR: Color = Color::rgb(0xee, 0xf1, 0xf6);
const C_TEXT: Color = Color::rgb(0x1f, 0x29, 0x37);
const C_MUTED: Color = Color::rgb(0x8a, 0x93, 0xa3);
const C_ACCENT: Color = Color::rgb(0x25, 0x63, 0xeb);
const C_SELECT: Color = Color { r: 0x25, g: 0x63, b: 0xeb, a: 70 };
const C_GOOD: Color = Color::rgb(0x16, 0xa3, 0x4a);
const C_BAD: Color = Color::rgb(0xdc, 0x26, 0x26);

const TAB_H: f32 = 36.0;
const TOOL_H: f32 = 44.0;
const CHROME_H: f32 = TAB_H + TOOL_H;

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}
impl Rect {
    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

// ───────────────────────── التبويبات ─────────────────────────

struct Tab {
    id: u64,
    title: String,
    url: String,
    history: Vec<String>,
    hist_idx: usize,
    page: Option<Page>,
    next_js: Option<Instant>,
    layout: Option<Layout>,
    layout_key: (i32, i32),
    scroll: f32,
    loading: bool,
    nav: u64,
    anchor: Option<String>,
}

impl Tab {
    fn new(id: u64) -> Tab {
        Tab {
            id,
            title: "تبويب جديد".into(),
            url: "about:blank".into(),
            history: Vec::new(),
            hist_idx: 0,
            page: None,
            next_js: None,
            layout: None,
            layout_key: (0, 0),
            scroll: 0.0,
            loading: false,
            nav: 0,
            anchor: None,
        }
    }
}

fn my_ok(y: f32, top: f32) -> bool {
    y >= top
}

fn display_url(u: &str) -> String {
    if u == "about:home" || u == "about:blank" { String::new() } else { u.to_string() }
}

fn split_fragment(u: &str) -> (&str, Option<&str>) {
    match u.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (u, None),
    }
}

// ───────────────────────── الرسم المساعد ─────────────────────────

fn make_label(fs: &mut FontSystem, text: &str, size: f32, bold: bool) -> Buffer {
    let mut buf = Buffer::new(fs, Metrics::new(size, size * 1.3));
    buf.set_wrap(Wrap::None);
    buf.set_size(None, None);
    let mut at = Attrs::new();
    if bold {
        at = at.weight(Weight::BOLD);
    }
    buf.set_text(text, &at, Shaping::Advanced, None);
    buf.shape_until_scroll(fs, false);
    buf
}

fn text_width(fs: &mut FontSystem, text: &str, size: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let buf = make_label(fs, text, size, false);
    buf.layout_runs().map(|r| r.line_w).fold(0.0, f32::max)
}

#[allow(clippy::too_many_arguments)]
fn label(cv: &mut Canvas, fs: &mut FontSystem, swash: &mut SwashCache, text: &str, x: f32, y: f32, size: f32, color: Color, max_w: f32, bold: bool) {
    if text.is_empty() || max_w <= 1.0 {
        return;
    }
    let mut buf = make_label(fs, text, size, bold);
    let saved = cv.clip;
    let nx0 = (x as i32).max(saved.0);
    let nx1 = ((x + max_w) as i32).min(saved.2);
    cv.clip = (nx0, saved.1, nx1, saved.3);
    let ox = x.round() as i32;
    let oy = y.round() as i32;
    let base = CColor::rgba(color.r, color.g, color.b, color.a);
    buf.draw(fs, swash, base, |px, py, w, h, c| {
        cv.fill_i(ox + px, oy + py, w as i32, h as i32, Color { r: c.r(), g: c.g(), b: c.b(), a: c.a() });
    });
    cv.clip = saved;
}

struct ChromeState {
    tabs: Vec<(String, bool, bool)>, // العنوان، نشط، يحمّل
    can_back: bool,
    can_forward: bool,
    loading: bool,
    addr: String,
    addr_focus: bool,
    addr_cursor: usize,
    addr_select_all: bool,
    secure: Option<bool>,
    status: Option<String>,
    scroll_frac: Option<(f32, f32)>, // بداية ونسبة المقبض
    time: f32,
}

struct Geo {
    s: f32,
    w: f32,
}

impl Geo {
    fn tab_rects(&self, n: usize) -> (Vec<Rect>, Rect) {
        let s = self.s;
        let new_w = 34.0 * s;
        let avail = (self.w - new_w - 10.0 * s).max(60.0 * s);
        let tw = (avail / n.max(1) as f32).clamp(80.0 * s, 230.0 * s);
        let mut v = Vec::new();
        for i in 0..n {
            v.push(Rect { x: 6.0 * s + i as f32 * tw, y: 5.0 * s, w: tw - 2.0 * s, h: TAB_H * s - 5.0 * s });
        }
        let nx = 6.0 * s + n as f32 * tw + 2.0 * s;
        (v, Rect { x: nx, y: 6.0 * s, w: 28.0 * s, h: 28.0 * s })
    }
    fn close_rect(&self, tab: Rect) -> Rect {
        let s = self.s;
        Rect { x: tab.x + tab.w - 22.0 * s, y: tab.y + (tab.h - 16.0 * s) / 2.0 + 1.0 * s, w: 16.0 * s, h: 16.0 * s }
    }
    fn back(&self) -> Rect {
        Rect { x: 8.0 * self.s, y: (TAB_H + 7.0) * self.s, w: 32.0 * self.s, h: 30.0 * self.s }
    }
    fn forward(&self) -> Rect {
        Rect { x: 44.0 * self.s, ..self.back() }
    }
    fn reload(&self) -> Rect {
        Rect { x: 80.0 * self.s, ..self.back() }
    }
    fn addr(&self) -> Rect {
        let s = self.s;
        Rect { x: 120.0 * s, y: (TAB_H + 7.0) * s, w: (self.w - 132.0 * s).max(50.0), h: 30.0 * s }
    }
}

fn draw_chrome(cv: &mut Canvas, fs: &mut FontSystem, swash: &mut SwashCache, st: &ChromeState, g: &Geo) {
    let s = g.s;
    cv.clip = (0, 0, cv.w, cv.h);
    cv.fill(0.0, 0.0, g.w, TAB_H * s, C_TABBAR);
    cv.fill(0.0, TAB_H * s, g.w, TOOL_H * s, C_TOOLBAR);
    cv.fill(0.0, CHROME_H * s - 1.0, g.w, 1.0, C_LINE);

    // التبويبات
    let (rects, plus) = g.tab_rects(st.tabs.len());
    for (i, r) in rects.iter().enumerate() {
        let (title, active, loading) = &st.tabs[i];
        if *active {
            cv.fill_round(r.x, r.y, r.w, r.h + 2.0 * s, 8.0 * s, C_TAB_ACTIVE);
            cv.fill(r.x, r.y + r.h - 6.0 * s, r.w, 8.0 * s, C_TAB_ACTIVE);
        }
        let t = if *loading { format!("⋯ {title}") } else { title.clone() };
        label(cv, fs, swash, &t, r.x + 10.0 * s, r.y + 6.0 * s, 13.0 * s, if *active { C_TEXT } else { Color::rgb(0x55, 0x5f, 0x70) }, r.w - 38.0 * s, false);
        let c = g.close_rect(*r);
        let cx = c.x + c.w / 2.0;
        let cy = c.y + c.h / 2.0;
        let d = 3.5 * s;
        cv.line(cx - d, cy - d, cx + d, cy + d, 1.3 * s, C_MUTED);
        cv.line(cx - d, cy + d, cx + d, cy - d, 1.3 * s, C_MUTED);
    }
    let (px, py) = (plus.x + plus.w / 2.0, plus.y + plus.h / 2.0);
    cv.line(px - 5.0 * s, py, px + 5.0 * s, py, 1.5 * s, Color::rgb(0x55, 0x5f, 0x70));
    cv.line(px, py - 5.0 * s, px, py + 5.0 * s, 1.5 * s, Color::rgb(0x55, 0x5f, 0x70));

    // أزرار التنقل
    let b = g.back();
    let col = |on: bool| if on { C_TEXT } else { Color::rgb(0xc3, 0xc9, 0xd4) };
    let (cx, cy) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
    let t = 1.8 * s;
    cv.line(cx + 3.0 * s, cy - 6.0 * s, cx - 3.5 * s, cy, t, col(st.can_back));
    cv.line(cx - 3.5 * s, cy, cx + 3.0 * s, cy + 6.0 * s, t, col(st.can_back));
    let f = g.forward();
    let (cx, cy) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
    cv.line(cx - 3.0 * s, cy - 6.0 * s, cx + 3.5 * s, cy, t, col(st.can_forward));
    cv.line(cx + 3.5 * s, cy, cx - 3.0 * s, cy + 6.0 * s, t, col(st.can_forward));
    let r = g.reload();
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    if st.loading {
        cv.line(cx - 5.0 * s, cy - 5.0 * s, cx + 5.0 * s, cy + 5.0 * s, t, C_TEXT);
        cv.line(cx - 5.0 * s, cy + 5.0 * s, cx + 5.0 * s, cy - 5.0 * s, t, C_TEXT);
    } else {
        let rad = 6.0 * s;
        let mut prev: Option<(f32, f32)> = None;
        for i in 0..=22 {
            let a = (40.0 + i as f32 * 14.0).to_radians();
            let p = (cx + rad * a.cos(), cy - rad * a.sin());
            if let Some(q) = prev {
                cv.line(q.0, q.1, p.0, p.1, t, C_TEXT);
            }
            prev = Some(p);
        }
        let a = 40.0f32.to_radians();
        let (ax, ay) = (cx + rad * a.cos(), cy - rad * a.sin());
        cv.line(ax, ay, ax + 5.0 * s, ay - 0.5 * s, t, C_TEXT);
        cv.line(ax, ay, ax + 0.5 * s, ay + 5.0 * s, t, C_TEXT);
    }

    // شريط العنوان
    let a = g.addr();
    cv.fill_round(a.x, a.y, a.w, a.h, a.h / 2.0, C_ADDR);
    if st.addr_focus {
        let o = 1.5 * s;
        cv.fill_round(a.x - o, a.y - o, a.w + 2.0 * o, a.h + 2.0 * o, (a.h + 2.0 * o) / 2.0, C_ACCENT);
        cv.fill_round(a.x, a.y, a.w, a.h, a.h / 2.0, Color::WHITE);
    }
    if let Some(sec) = st.secure {
        let dot = if sec { C_GOOD } else { C_BAD };
        cv.fill_round(a.x + 12.0 * s, a.y + a.h / 2.0 - 4.0 * s, 8.0 * s, 8.0 * s, 4.0 * s, dot);
    }
    let tx = a.x + 28.0 * s;
    let size = 14.5 * s;
    let ty = a.y + (a.h - size * 1.3) / 2.0;
    let max_w = a.w - 40.0 * s;
    if st.addr.is_empty() && !st.addr_focus {
        label(cv, fs, swash, "ابحث أو اكتب عنوانًا", tx, ty, size, C_MUTED, max_w, false);
    } else {
        if st.addr_focus && st.addr_select_all && !st.addr.is_empty() {
            let w = text_width(fs, &st.addr, size).min(max_w);
            cv.fill(tx, ty, w, size * 1.3, C_SELECT);
        }
        label(cv, fs, swash, &st.addr, tx, ty, size, C_TEXT, max_w, false);
        if st.addr_focus && (st.time * 1.6) as i32 % 2 == 0 && !st.addr_select_all {
            let prefix: String = st.addr.chars().take(st.addr_cursor).collect();
            let cx = tx + text_width(fs, &prefix, size);
            cv.fill(cx, ty, 1.5 * s, size * 1.3, C_TEXT);
        }
    }

    // شريط التحميل
    if st.loading {
        let w = g.w * 0.3;
        let x = ((st.time * 0.9) % 1.0) * (g.w + w) - w;
        cv.fill(x.max(0.0), CHROME_H * s - 2.5 * s, (x + w).min(g.w) - x.max(0.0), 2.5 * s, C_ACCENT);
    }

    // شريط التمرير
    if let Some((start, frac)) = st.scroll_frac {
        let top = CHROME_H * s;
        let h = cv.h as f32 - top;
        cv.clip = (0, top as i32, cv.w, cv.h);
        cv.fill_round(g.w - 9.0 * s, top + start * h + 2.0 * s, 6.0 * s, (frac * h - 4.0 * s).max(24.0 * s), 3.0 * s, Color { r: 0, g: 0, b: 0, a: 90 });
    }

    // شريط الحالة (رابط تحت المؤشر)
    if let Some(text) = &st.status {
        cv.clip = (0, 0, cv.w, cv.h);
        let size = 12.5 * s;
        let w = (text_width(fs, text, size) + 18.0 * s).min(g.w * 0.8);
        let h = size * 1.3 + 8.0 * s;
        let y = cv.h as f32 - h;
        cv.fill(0.0, y, w, h, Color::rgb(0xf3, 0xf4, 0xf6));
        cv.fill(0.0, y, w, 1.0, C_LINE);
        label(cv, fs, swash, text, 9.0 * s, y + 4.0 * s, size, C_TEXT, w - 12.0 * s, false);
    }
    cv.clip = (0, 0, cv.w, cv.h);
}

// ───────────────────────── التطبيق ─────────────────────────

pub struct App {
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    fs: FontSystem,
    swash: SwashCache,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    addr: String,
    addr_cursor: usize,
    addr_focus: bool,
    addr_select_all: bool,
    mouse: (f32, f32),
    mods: ModifiersState,
    scale: f32,
    size: (u32, u32),
    hover_link: Option<String>,
    clipboard: Option<arboard::Clipboard>,
    start: Instant,
    initial: Vec<String>,
    js_enabled: bool,
    focus: Option<DomNode>,
    caret: usize,
}

impl App {
    pub fn new(proxy: EventLoopProxy<UserEvent>, initial: Vec<String>, js_enabled: bool) -> App {
        App {
            proxy,
            window: None,
            surface: None,
            fs: FontSystem::new(),
            swash: SwashCache::new(),
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            addr: String::new(),
            addr_cursor: 0,
            addr_focus: false,
            addr_select_all: false,
            mouse: (0.0, 0.0),
            mods: ModifiersState::empty(),
            scale: 1.0,
            size: (1200, 800),
            hover_link: None,
            clipboard: arboard::Clipboard::new().ok(),
            start: Instant::now(),
            initial,
            js_enabled,
            focus: None,
            caret: 0,
        }
    }

    fn geo(&self) -> Geo {
        Geo { s: self.scale, w: self.size.0 as f32 }
    }

    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    // ───── التبويبات والتنقل ─────

    fn new_tab(&mut self, url: &str, focus_addr_if_blank: bool) {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab::new(id));
        self.active = self.tabs.len() - 1;
        self.navigate(url.to_string(), true);
        if focus_addr_if_blank && (url == "about:home" || url == "about:blank") {
            self.focus_addr();
        }
    }

    fn close_tab(&mut self, idx: usize, el: &ActiveEventLoop) {
        if self.tabs.len() <= 1 {
            el.exit();
            return;
        }
        self.tabs.remove(idx);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if idx < self.active {
            self.active -= 1;
        }
        self.sync_addr();
        self.update_window_title();
        self.redraw();
    }

    fn switch_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            self.active = idx;
            self.focus = None;
            self.tabs[idx].next_js = Some(Instant::now());
            self.addr_focus = false;
            self.sync_addr();
            self.update_window_title();
            self.redraw();
        }
    }

    fn sync_addr(&mut self) {
        if let Some(t) = self.tabs.get(self.active) {
            self.addr = display_url(&t.url);
            self.addr_cursor = self.addr.chars().count();
        }
        self.addr_select_all = false;
    }

    fn focus_addr(&mut self) {
        self.addr_focus = true;
        self.addr_select_all = true;
        self.addr_cursor = self.addr.chars().count();
        self.redraw();
    }

    fn update_window_title(&self) {
        if let (Some(w), Some(t)) = (&self.window, self.tabs.get(self.active)) {
            let js = if self.js_enabled { "" } else { " [JS معطّل]" };
            w.set_title(&format!("{} — متصفح Rust{}", t.title, js));
        }
    }

    fn navigate(&mut self, url: String, push: bool) {
        self.navigate_req(url, None, push);
    }

    fn navigate_req(&mut self, url: String, body: Option<String>, push: bool) {
        self.focus = None;
        let idx = self.active;
        let Some(tab) = self.tabs.get_mut(idx) else { return };
        // الانتقال داخل نفس الصفحة (#fragment)
        let (new_base, frag) = split_fragment(&url);
        let (cur_base, _) = split_fragment(&tab.url);
        if body.is_none() && tab.layout.is_some() && new_base == cur_base && frag.is_some() && !url.starts_with("about:") {
            if push {
                tab.history.truncate(tab.hist_idx + 1);
                tab.history.push(url.clone());
                tab.hist_idx = tab.history.len() - 1;
            }
            tab.url = url.clone();
            if let (Some(l), Some(f)) = (&tab.layout, frag) {
                tab.scroll = l.anchors.get(f).copied().unwrap_or(0.0).max(0.0);
            }
            self.sync_addr();
            self.redraw();
            return;
        }
        tab.nav += 1;
        tab.loading = true;
        tab.url = url.clone();
        tab.anchor = frag.map(|s| s.to_string());
        if push {
            tab.history.truncate(if tab.history.is_empty() { 0 } else { tab.hist_idx + 1 });
            tab.history.push(url.clone());
            tab.hist_idx = tab.history.len() - 1;
        }
        let (id, nav) = (tab.id, tab.nav);
        let proxy = self.proxy.clone();
        let fetch_url = new_base.to_string();
        std::thread::spawn(move || {
            let result = net::fetch_page_req(&fetch_url, body.as_deref());
            let _ = proxy.send_event(UserEvent::Loaded { tab: id, nav, result });
        });
        self.sync_addr();
        self.redraw();
    }

    fn on_loaded(&mut self, tab_id: u64, nav: u64, result: Result<Fetched, String>) {
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        let (sw, sh, scale, js) = (self.size.0, self.size.1, self.scale, self.js_enabled);
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else { return };
        if tab.nav != nav {
            return;
        }
        tab.loading = false;
        let fetched = match result {
            Ok(f) => f,
            Err(e) => Fetched::simple(&tab.url.clone(), net::error_page(&tab.url, &e)),
        };
        let had_frag = tab.anchor.clone();
        let final_url = match &had_frag {
            Some(f) if !fetched.url.contains('#') => format!("{}#{}", fetched.url, f),
            _ => fetched.url.clone(),
        };
        if tab.hist_idx < tab.history.len() {
            tab.history[tab.hist_idx] = final_url.clone();
        }
        tab.url = final_url;
        let view = (sw as f32 / scale, (sh as f32 - CHROME_H * scale).max(100.0) / scale);
        tab.page = Some(Page::load(&fetched, view, scale, js));
        tab.next_js = Some(Instant::now());
        tab.layout = None;
        tab.scroll = 0.0;
        if active_id == Some(tab_id) {
            self.ensure_layout();
            self.sync_addr();
        }
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if let (Some(l), Some(f)) = (&t.layout, t.anchor.take()) {
                t.scroll = l.anchors.get(&f).copied().unwrap_or(0.0).max(0.0);
            }
            if let Some(l) = &t.layout {
                t.title = l.title.clone().unwrap_or_else(|| {
                    url::Url::parse(&t.url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_else(|| "تبويب جديد".into())
                });
            }
        }
        self.update_window_title();
        self.redraw();
    }

    fn ensure_layout(&mut self) {
        let (w, h) = self.size;
        let key = (w as i32, (self.scale * 100.0) as i32);
        let scale = self.scale;
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if tab.layout.is_some() && tab.layout_key == key {
            return;
        }
        if let Some(p) = &tab.page {
            let view_h = (h as f32 - CHROME_H * scale).max(100.0);
            let layout = p.layout(&mut self.fs, w as f32, view_h, scale);
            if let Some(js) = tab.page.as_mut().and_then(|p| p.js.as_mut()) {
                let rects: Vec<(usize, [f32; 4])> = layout.regions.iter().map(|r| (std::rc::Rc::as_ptr(&r.node) as usize, [r.x / scale, r.y / scale, r.w / scale, r.h / scale])).collect();
                js.set_rects(&rects);
            }
            tab.layout = Some(layout);
            tab.layout_key = key;
        }
    }

    fn refresh_title(&mut self, idx: usize) {
        if let Some(t) = self.tabs.get_mut(idx) {
            if let Some(l) = &t.layout {
                t.title = l.title.clone().unwrap_or_else(|| {
                    url::Url::parse(&t.url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_else(|| "تبويب جديد".into())
                });
            }
        }
        if idx == self.active {
            self.update_window_title();
        }
    }

    /// بعد تنفيذ أي JavaScript: إعادة التخطيط إن تغيّر الـ DOM، ومعالجة طلبات التنقل. يرجع true إذا تغيّر المحتوى.
    fn after_js(&mut self, idx: usize) -> bool {
        let (dirty, nav, reload) = match self.tabs.get_mut(idx).and_then(|t| t.page.as_mut()).and_then(|p| p.js.as_mut()) {
            Some(js) => (js.take_dirty(), js.take_nav(), js.take_reload()),
            None => (false, None, false),
        };
        if dirty {
            if let Some(t) = self.tabs.get_mut(idx) {
                t.layout = None;
            }
            if idx == self.active {
                self.ensure_layout();
                self.clamp_scroll();
            }
            self.refresh_title(idx);
        }
        let submit = self.tabs.get_mut(idx).and_then(|t| t.page.as_mut()).and_then(|p| p.js.as_mut()).and_then(|js| js.take_submit());
        if let Some(form) = submit {
            if idx == self.active {
                self.submit_form(form, None, false);
            }
        }
        if idx == self.active {
            if let Some(u) = nav {
                self.navigate(u, true);
            } else if reload {
                self.reload();
            }
        }
        dirty
    }

    fn view_h(&self) -> f32 {
        (self.size.1 as f32 - CHROME_H * self.scale).max(1.0)
    }

    fn clamp_scroll(&mut self) {
        let vh = self.view_h();
        if let Some(t) = self.tabs.get_mut(self.active) {
            let max = t.layout.as_ref().map_or(0.0, |l| (l.height - vh).max(0.0));
            t.scroll = t.scroll.clamp(0.0, max);
        }
    }

    fn scroll_by(&mut self, dy: f32) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.scroll += dy;
        }
        self.clamp_scroll();
        let sc = self.scale;
        if let Some(t) = self.tabs.get_mut(self.active) {
            let y = t.scroll / sc;
            if let Some(js) = t.page.as_mut().and_then(|p| p.js.as_mut()) {
                js.set_scroll(y);
            }
        }
        self.update_hover();
        self.redraw();
    }

    fn link_under_mouse(&self) -> Option<String> {
        let t = self.tabs.get(self.active)?;
        let l = t.layout.as_ref()?;
        let top = CHROME_H * self.scale;
        if self.mouse.1 < top {
            return None;
        }
        let idx = layout::link_at(l, self.mouse.0, self.mouse.1 - top + t.scroll, self.mouse.1 - top)?;
        l.links.get(idx).cloned()
    }

    fn update_hover(&mut self) {
        let new = self.link_under_mouse();
        if new != self.hover_link {
            self.hover_link = new;
            self.redraw();
        }
        let g = self.geo();
        let (mx, my) = self.mouse;
        let over_input = {
            let top = CHROME_H * self.scale;
            self.tabs.get(self.active).and_then(|t| t.layout.as_ref().map(|l| (l, t.scroll))).and_then(|(l, sc)| if my_ok(self.mouse.1, top) { layout::hit_node(l, self.mouse.0, self.mouse.1 - top + sc, self.mouse.1 - top) } else { None }).and_then(|n| Self::control_of(&n)).map(|c| Self::is_text_ctl(&c)).unwrap_or(false)
        };
        let icon = if self.hover_link.is_some() {
            CursorIcon::Pointer
        } else if over_input {
            CursorIcon::Text
        } else if g.addr().contains(mx, my) {
            CursorIcon::Text
        } else if g.back().contains(mx, my) || g.forward().contains(mx, my) || g.reload().contains(mx, my) {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        };
        if let Some(w) = &self.window {
            w.set_cursor(icon);
        }
    }

    fn go_back(&mut self) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            if t.hist_idx > 0 {
                t.hist_idx -= 1;
                let u = t.history[t.hist_idx].clone();
                self.navigate(u, false);
            }
        }
    }

    fn go_forward(&mut self) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            if t.hist_idx + 1 < t.history.len() {
                t.hist_idx += 1;
                let u = t.history[t.hist_idx].clone();
                self.navigate(u, false);
            }
        }
    }

    fn reload(&mut self) {
        if let Some(t) = self.tabs.get(self.active) {
            let u = split_fragment(&t.url).0.to_string();
            self.navigate(u, false);
        }
    }

    fn submit_addr(&mut self) {
        let url = net::normalize_input(&self.addr);
        self.addr_focus = false;
        self.addr_select_all = false;
        self.navigate(url, true);
    }

    // ───── الإدخال ─────

    fn on_mouse_press(&mut self, button: MouseButton, el: &ActiveEventLoop) {
        let g = self.geo();
        let (mx, my) = self.mouse;
        if my < TAB_H * g.s {
            let (rects, plus) = g.tab_rects(self.tabs.len());
            if plus.contains(mx, my) {
                self.new_tab("about:home", true);
                return;
            }
            for (i, r) in rects.iter().enumerate() {
                if r.contains(mx, my) {
                    if button == MouseButton::Middle || g.close_rect(*r).contains(mx, my) {
                        self.close_tab(i, el);
                    } else {
                        self.switch_tab(i);
                    }
                    return;
                }
            }
            return;
        }
        if my < CHROME_H * g.s {
            if g.back().contains(mx, my) {
                self.go_back();
            } else if g.forward().contains(mx, my) {
                self.go_forward();
            } else if g.reload().contains(mx, my) {
                self.reload();
            } else if g.addr().contains(mx, my) {
                if !self.addr_focus {
                    self.focus_addr();
                } else {
                    self.addr_select_all = false;
                    // ضع المؤشر حسب موضع النقر
                    let a = g.addr();
                    let size = 14.5 * g.s;
                    let rel = mx - (a.x + 28.0 * g.s);
                    let chars: Vec<char> = self.addr.chars().collect();
                    let mut best = chars.len();
                    for i in 0..=chars.len() {
                        let prefix: String = chars[..i].iter().collect();
                        if text_width(&mut self.fs, &prefix, size) >= rel {
                            best = i;
                            break;
                        }
                    }
                    self.addr_cursor = best;
                }
                self.redraw();
            }
            return;
        }
        // منطقة الصفحة
        if self.addr_focus {
            self.addr_focus = false;
            self.sync_addr();
        }
        let top = CHROME_H * g.s;
        let link = self.link_under_mouse();
        let mut allowed = true;
        self.focus = None;
        let nav_before = self.tabs.get(self.active).map_or(0, |t| t.nav);
        let mut hit_for_ctl: Option<DomNode> = None;
        if button == MouseButton::Left {
            let idx = self.active;
            let scroll = self.tabs.get(idx).map_or(0.0, |t| t.scroll);
            let hit = self.tabs.get(idx).and_then(|t| t.layout.as_ref()).and_then(|l| layout::hit_node(l, mx, my - top + scroll, my - top));
            hit_for_ctl = hit.clone();
            if let Some(node) = hit {
                if let Some(js) = self.tabs.get_mut(idx).and_then(|t| t.page.as_mut()).and_then(|p| p.js.as_mut()) {
                    allowed = js.click(&node, mx, my - top + scroll);
                    self.after_js(idx);
                }
            }
        }
        let navigated = self.tabs.get(self.active).map_or(0, |t| t.nav) != nav_before;
        if allowed && !navigated {
            if let Some(n) = hit_for_ctl {
                self.control_click(&n);
            }
        }
        let navigated = self.tabs.get(self.active).map_or(0, |t| t.nav) != nav_before;
        if let Some(url) = link {
            if button == MouseButton::Middle || self.mods.control_key() {
                self.new_tab(&url, false);
            } else if button == MouseButton::Left && allowed && !navigated {
                self.navigate(url, true);
            }
        }
        self.redraw();
    }

    // ───── النماذج ─────

    fn control_of(node: &DomNode) -> Option<DomNode> {
        let mut cur = Some(node.clone());
        while let Some(c) = cur {
            if layout::control_kind(&c).is_some() || crate::dom::tag(&c) == Some("button") {
                return Some(c);
            }
            cur = crate::dom::parent(&c);
        }
        None
    }

    fn ctl_value(n: &DomNode) -> String {
        if crate::dom::tag(n) == Some("textarea") {
            crate::dom::text_content(n)
        } else {
            crate::dom::attr(n, "value").unwrap_or_default()
        }
    }

    fn set_ctl_value(n: &DomNode, v: &str) {
        if crate::dom::tag(n) == Some("textarea") {
            crate::dom::set_text(n, v);
        } else {
            crate::dom::set_attr(n, "value", v);
        }
    }

    fn is_text_ctl(n: &DomNode) -> bool {
        matches!(layout::control_kind(n), Some(Ctl::Text) | Some(Ctl::Password) | Some(Ctl::Textarea))
    }

    fn dom_changed(&mut self, ctrl: &DomNode, ev: &[&str]) {
        let idx = self.active;
        if let Some(js) = self.tabs.get_mut(idx).and_then(|t| t.page.as_mut()).and_then(|p| p.js.as_mut()) {
            for e in ev {
                js.dispatch_simple(ctrl, e);
            }
        }
        if let Some(t) = self.tabs.get_mut(idx) {
            t.layout = None;
        }
        self.ensure_layout();
        self.clamp_scroll();
        self.after_js(idx);
        self.redraw();
    }

    fn control_click(&mut self, node: &DomNode) {
        let Some(c) = Self::control_of(node) else { return };
        let tag = crate::dom::tag(&c).unwrap_or("").to_string();
        match layout::control_kind(&c) {
            Some(Ctl::Text) | Some(Ctl::Password) | Some(Ctl::Textarea) => {
                self.focus = Some(c.clone());
                let v = Self::ctl_value(&c);
                let n = v.chars().count();
                // ضع المؤشر حسب موضع النقر
                self.caret = n;
                let (mx, scroll) = (self.mouse.0, 0.0f32);
                let _ = scroll;
                if let Some(ctl) = self.tabs.get(self.active).and_then(|t| t.layout.as_ref()).and_then(|l| l.controls.iter().find(|k| std::rc::Rc::ptr_eq(&k.node, &c))) {
                    let (cx, cw, fpx) = (ctl.x, ctl.w, ctl.font_px);
                    let chars: Vec<char> = if layout::control_kind(&c) == Some(Ctl::Password) { vec!['•'; n] } else { v.chars().collect() };
                    let rtl = chars.iter().any(|ch| ('\u{0590}'..='\u{08ff}').contains(ch));
                    let rel = if rtl { cx + cw - mx } else { mx - cx };
                    let mut best = n;
                    for i in 0..=n {
                        let prefix: String = chars[..i].iter().collect();
                        if text_width(&mut self.fs, &prefix, fpx) >= rel {
                            best = i;
                            break;
                        }
                    }
                    self.caret = best;
                }
            }
            Some(Ctl::Check) => {
                if crate::dom::attr(&c, "checked").is_some() {
                    crate::dom::remove_attr(&c, "checked");
                } else {
                    crate::dom::set_attr(&c, "checked", "");
                }
                self.dom_changed(&c, &["input", "change"]);
            }
            Some(Ctl::Radio) => {
                forms::select_radio(&c);
                self.dom_changed(&c, &["input", "change"]);
            }
            Some(Ctl::Select) => {
                forms::cycle_select(&c);
                self.dom_changed(&c, &["input", "change"]);
            }
            Some(Ctl::Button) | None => {
                let ty = crate::dom::attr(&c, "type").unwrap_or_default().to_ascii_lowercase();
                let is_submit = if tag == "button" { ty.is_empty() || ty == "submit" } else { ty == "submit" || ty == "image" };
                if is_submit {
                    if let Some(form) = forms::find_form(&c) {
                        self.submit_form(form, Some(&c), true);
                    }
                }
            }
        }
        self.redraw();
    }

    fn submit_form(&mut self, form: DomNode, submitter: Option<&DomNode>, fire_event: bool) {
        let idx = self.active;
        if fire_event {
            if let Some(js) = self.tabs.get_mut(idx).and_then(|t| t.page.as_mut()).and_then(|p| p.js.as_mut()) {
                if !js.dispatch_simple(&form, "submit") {
                    self.after_js(idx);
                    return;
                }
            }
        }
        let Some(tab) = self.tabs.get(idx) else { return };
        let base = tab.page.as_ref().map(|p| p.base.clone()).unwrap_or_else(|| tab.url.clone());
        if let Some(sub) = forms::build(&form, submitter, &base, &tab.url) {
            self.navigate_req(sub.url, if sub.post { Some(sub.body) } else { None }, true);
        }
    }

    /// تحرير الحقل المركَّز عليه. يرجع true إذا استُهلك الحدث.
    fn edit_focused(&mut self, c: &DomNode, event: &winit::event::KeyEvent, ctrl: bool, alt: bool, shift: bool) -> bool {
        let is_area = layout::control_kind(c) == Some(Ctl::Textarea);
        let mut chars: Vec<char> = Self::ctl_value(c).chars().collect();
        let mut changed = false;
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.focus = None;
                self.redraw();
                return true;
            }
            Key::Named(NamedKey::Tab) => {
                let list: Vec<DomNode> = self
                    .tabs
                    .get(self.active)
                    .and_then(|t| t.layout.as_ref())
                    .map(|l| l.controls.iter().filter(|k| Self::is_text_ctl(&k.node)).map(|k| k.node.clone()).collect())
                    .unwrap_or_default();
                if let Some(pos) = list.iter().position(|n| std::rc::Rc::ptr_eq(n, c)) {
                    let next = if shift { (pos + list.len() - 1) % list.len() } else { (pos + 1) % list.len() };
                    self.focus = Some(list[next].clone());
                    self.caret = Self::ctl_value(&list[next]).chars().count();
                }
                self.redraw();
                return true;
            }
            Key::Named(NamedKey::Enter) => {
                if is_area {
                    chars.insert(self.caret.min(chars.len()), '\n');
                    self.caret += 1;
                    changed = true;
                } else {
                    if let Some(form) = forms::find_form(c) {
                        self.submit_form(form, None, true);
                    }
                    return true;
                }
            }
            Key::Named(NamedKey::Backspace) => {
                if self.caret > 0 {
                    chars.remove(self.caret - 1);
                    self.caret -= 1;
                    changed = true;
                }
            }
            Key::Named(NamedKey::Delete) => {
                if self.caret < chars.len() {
                    chars.remove(self.caret);
                    changed = true;
                }
            }
            Key::Named(NamedKey::ArrowLeft) if !alt => self.caret = self.caret.saturating_sub(1),
            Key::Named(NamedKey::ArrowRight) if !alt => self.caret = (self.caret + 1).min(chars.len()),
            Key::Named(NamedKey::Home) => self.caret = 0,
            Key::Named(NamedKey::End) => self.caret = chars.len(),
            Key::Character(k) if ctrl && k.to_lowercase() == "v" => {
                if let Some(text) = self.clipboard.as_mut().and_then(|cb| cb.get_text().ok()) {
                    let t = if is_area { text } else { text.replace(['\n', '\r'], " ") };
                    for ch in t.chars() {
                        chars.insert(self.caret.min(chars.len()), ch);
                        self.caret += 1;
                    }
                    changed = true;
                }
            }
            _ => {
                if ctrl || alt {
                    return false;
                }
                match &event.text {
                    Some(t) if t.chars().any(|ch| !ch.is_control()) => {
                        for ch in t.chars().filter(|ch| !ch.is_control()) {
                            chars.insert(self.caret.min(chars.len()), ch);
                            self.caret += 1;
                        }
                        changed = true;
                    }
                    _ => return false,
                }
            }
        }
        if changed {
            let v: String = chars.into_iter().collect();
            Self::set_ctl_value(c, &v);
            self.dom_changed(c, &["input"]);
        } else {
            self.redraw();
        }
        true
    }

    fn addr_insert(&mut self, s: &str) {
        if self.addr_select_all {
            self.addr.clear();
            self.addr_cursor = 0;
            self.addr_select_all = false;
        }
        let mut chars: Vec<char> = self.addr.chars().collect();
        for ch in s.chars().filter(|c| !c.is_control()) {
            chars.insert(self.addr_cursor.min(chars.len()), ch);
            self.addr_cursor += 1;
        }
        self.addr = chars.into_iter().collect();
    }

    fn on_key(&mut self, event: winit::event::KeyEvent, el: &ActiveEventLoop) {
        if event.state != ElementState::Pressed {
            return;
        }
        let ctrl = self.mods.control_key() || self.mods.super_key();
        let alt = self.mods.alt_key();
        let shift = self.mods.shift_key();

        if ctrl {
            if let Key::Character(c) = &event.logical_key {
                match c.to_lowercase().as_str() {
                    "t" => return self.new_tab("about:home", true),
                    "w" => return self.close_tab(self.active, el),
                    "l" => return self.focus_addr(),
                    "r" => return self.reload(),
                    "j" => {
                        self.js_enabled = !self.js_enabled;
                        self.update_window_title();
                        return self.reload();
                    }
                    "a" if self.addr_focus => {
                        self.addr_select_all = true;
                        return self.redraw();
                    }
                    "c" if self.addr_focus => {
                        if let Some(cb) = &mut self.clipboard {
                            let _ = cb.set_text(self.addr.clone());
                        }
                        return;
                    }
                    "x" if self.addr_focus => {
                        if let Some(cb) = &mut self.clipboard {
                            let _ = cb.set_text(self.addr.clone());
                        }
                        self.addr.clear();
                        self.addr_cursor = 0;
                        self.addr_select_all = false;
                        return self.redraw();
                    }
                    "v" if self.addr_focus => {
                        if let Some(text) = self.clipboard.as_mut().and_then(|c| c.get_text().ok()) {
                            let one_line = text.replace(['\n', '\r'], " ");
                            self.addr_insert(&one_line);
                        }
                        return self.redraw();
                    }
                    d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() && d != "0" => {
                        let i = (d.as_bytes()[0] - b'1') as usize;
                        let i = if i == 8 { self.tabs.len() - 1 } else { i };
                        return self.switch_tab(i);
                    }
                    _ => {}
                }
            }
            if let Key::Named(NamedKey::Tab) = &event.logical_key {
                let n = self.tabs.len();
                let next = if shift { (self.active + n - 1) % n } else { (self.active + 1) % n };
                return self.switch_tab(next);
            }
        }

        match &event.logical_key {
            Key::Named(NamedKey::F5) => return self.reload(),
            Key::Named(NamedKey::F6) => return self.focus_addr(),
            Key::Named(NamedKey::ArrowLeft) if alt => return self.go_back(),
            Key::Named(NamedKey::ArrowRight) if alt => return self.go_forward(),
            _ => {}
        }

        if self.addr_focus {
            let len = self.addr.chars().count();
            match &event.logical_key {
                Key::Named(NamedKey::Enter) => return self.submit_addr(),
                Key::Named(NamedKey::Escape) => {
                    self.addr_focus = false;
                    self.sync_addr();
                }
                Key::Named(NamedKey::Backspace) => {
                    if self.addr_select_all {
                        self.addr.clear();
                        self.addr_cursor = 0;
                        self.addr_select_all = false;
                    } else if self.addr_cursor > 0 {
                        let mut chars: Vec<char> = self.addr.chars().collect();
                        chars.remove(self.addr_cursor - 1);
                        self.addr = chars.into_iter().collect();
                        self.addr_cursor -= 1;
                    }
                }
                Key::Named(NamedKey::Delete) => {
                    if self.addr_select_all {
                        self.addr.clear();
                        self.addr_cursor = 0;
                        self.addr_select_all = false;
                    } else if self.addr_cursor < len {
                        let mut chars: Vec<char> = self.addr.chars().collect();
                        chars.remove(self.addr_cursor);
                        self.addr = chars.into_iter().collect();
                    }
                }
                Key::Named(NamedKey::ArrowLeft) => {
                    self.addr_select_all = false;
                    self.addr_cursor = self.addr_cursor.saturating_sub(1);
                }
                Key::Named(NamedKey::ArrowRight) => {
                    self.addr_select_all = false;
                    self.addr_cursor = (self.addr_cursor + 1).min(len);
                }
                Key::Named(NamedKey::Home) => {
                    self.addr_select_all = false;
                    self.addr_cursor = 0;
                }
                Key::Named(NamedKey::End) => {
                    self.addr_select_all = false;
                    self.addr_cursor = len;
                }
                _ => {
                    if !ctrl && !alt {
                        if let Some(t) = &event.text {
                            self.addr_insert(t.as_str());
                        }
                    }
                }
            }
            return self.redraw();
        }

        if let Some(c) = self.focus.clone() {
            if self.edit_focused(&c, &event, ctrl, alt, shift) {
                return;
            }
        }

        // تمرير الصفحة
        let s = self.scale;
        let vh = self.view_h();
        match &event.logical_key {
            Key::Named(NamedKey::ArrowDown) => self.scroll_by(50.0 * s),
            Key::Named(NamedKey::ArrowUp) => self.scroll_by(-50.0 * s),
            Key::Named(NamedKey::PageDown) => self.scroll_by(vh * 0.9),
            Key::Named(NamedKey::PageUp) => self.scroll_by(-vh * 0.9),
            Key::Named(NamedKey::Space) => self.scroll_by(if shift { -vh * 0.9 } else { vh * 0.9 }),
            Key::Named(NamedKey::Home) => self.scroll_by(-1e9),
            Key::Named(NamedKey::End) => self.scroll_by(1e9),
            _ => {}
        }
    }

    // ───── الرسم ─────

    fn paint(&mut self) {
        self.ensure_layout();
        self.clamp_scroll();
        let (w, h) = self.size;
        let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) else { return };
        let geo = self.geo();
        let vh = self.view_h();

        let tab_titles: Vec<(String, bool, bool)> = self.tabs.iter().enumerate().map(|(i, t)| (t.title.clone(), i == self.active, t.loading)).collect();
        let cur = self.tabs.get(self.active);
        let secure = cur.and_then(|t| {
            if t.url.starts_with("https://") {
                Some(true)
            } else if t.url.starts_with("http://") {
                Some(false)
            } else {
                None
            }
        });
        let scroll_frac = cur.and_then(|t| {
            let l = t.layout.as_ref()?;
            if l.height > vh + 1.0 { Some((t.scroll / l.height, vh / l.height)) } else { None }
        });
        let state = ChromeState {
            tabs: tab_titles,
            can_back: cur.map_or(false, |t| t.hist_idx > 0),
            can_forward: cur.map_or(false, |t| t.hist_idx + 1 < t.history.len()),
            loading: cur.map_or(false, |t| t.loading),
            addr: self.addr.clone(),
            addr_focus: self.addr_focus,
            addr_cursor: self.addr_cursor,
            addr_select_all: self.addr_select_all,
            secure,
            status: self.hover_link.clone(),
            scroll_frac,
            time: self.start.elapsed().as_secs_f32(),
        };

        let Some(surface) = self.surface.as_mut() else { return };
        if surface.resize(nw, nh).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else { return };
        let mut cv = Canvas::new(&mut buffer, w as i32, h as i32);
        let top = CHROME_H * geo.s;
        let (bg, scroll) = match self.tabs.get(self.active).and_then(|t| t.layout.as_ref().map(|l| (l.canvas_bg, t.scroll))) {
            Some(v) => v,
            None => (Color::WHITE, 0.0),
        };
        cv.clear(bg);
        cv.clip = (0, top as i32, w as i32, h as i32);
        if let Some(l) = self.tabs.get_mut(self.active).and_then(|t| t.layout.as_mut()) {
            cv.draw_layout(l, &mut self.fs, &mut self.swash, top, scroll);
        }
        if let Some(f) = self.focus.clone() {
            let found = self
                .tabs
                .get(self.active)
                .and_then(|t| t.layout.as_ref())
                .and_then(|l| l.controls.iter().find(|k| std::rc::Rc::ptr_eq(&k.node, &f)).map(|k| (k.x, k.y, k.w, k.h, k.font_px)));
            if let Some((cx, cy, cw, ch, fpx)) = found {
                cv.clip = (0, top as i32, w as i32, h as i32);
                let sy = top + cy - scroll;
                let o = 4.0 * geo.s;
                let t = 2.0 * geo.s;
                cv.fill(cx - o, sy - o, cw + 2.0 * o, t, C_ACCENT);
                cv.fill(cx - o, sy + ch + o - t, cw + 2.0 * o, t, C_ACCENT);
                cv.fill(cx - o, sy - o, t, ch + 2.0 * o, C_ACCENT);
                cv.fill(cx + cw + o - t, sy - o, t, ch + 2.0 * o, C_ACCENT);
                if ((self.start.elapsed().as_secs_f32() * 1.6) as i32) % 2 == 0 {
                    let v = Self::ctl_value(&f);
                    let all: Vec<char> = if layout::control_kind(&f) == Some(Ctl::Password) { vec!['•'; v.chars().count()] } else { v.chars().collect() };
                    let upto: String = all[..self.caret.min(all.len())].iter().collect();
                    let line = upto.matches('\n').count();
                    let last_line: &str = upto.rsplit('\n').next().unwrap_or("");
                    let rtl = all.iter().any(|ch| ('\u{0590}'..='\u{08ff}').contains(ch));
                    let tw = text_width(&mut self.fs, last_line, fpx);
                    let x = if rtl { cx + cw - tw } else { cx + tw };
                    cv.fill(x, sy + line as f32 * fpx * 1.35, 1.5 * geo.s, fpx * 1.25, C_TEXT);
                }
            }
        }
        draw_chrome(&mut cv, &mut self.fs, &mut self.swash, &state, &geo);
        let _ = buffer.present();
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("متصفح Rust")
            .with_inner_size(LogicalSize::new(1200.0, 800.0))
            .with_min_inner_size(LogicalSize::new(480.0, 320.0));
        let window = Arc::new(el.create_window(attrs).expect("إنشاء النافذة"));
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        self.scale = window.scale_factor() as f32;
        let sz = window.inner_size();
        self.size = (sz.width, sz.height);
        self.surface = Some(surface);
        self.window = Some(window);
        let initial = std::mem::take(&mut self.initial);
        if initial.is_empty() {
            self.new_tab("about:home", false);
        } else {
            for u in initial {
                self.new_tab(&net::normalize_input(&u), false);
            }
            self.active = 0;
            self.sync_addr();
        }
        self.redraw();
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, ev: UserEvent) {
        match ev {
            UserEvent::Loaded { tab, nav, result } => self.on_loaded(tab, nav, result),
            UserEvent::JsNet => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.next_js = Some(Instant::now());
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(sz) => {
                self.size = (sz.width.max(1), sz.height.max(1));
                self.clamp_scroll();
                self.redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor as f32;
                self.redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x as f32, position.y as f32);
                self.update_hover();
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => self.on_mouse_press(button, el),
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 60.0 * self.scale,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32),
                };
                self.scroll_by(dy);
            }
            WindowEvent::KeyboardInput { event, .. } => self.on_key(event, el),
            WindowEvent::RedrawRequested => self.paint(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let mut wake: Option<Instant> = None;
        if self.tabs.iter().any(|t| t.loading) || self.addr_focus || self.focus.is_some() {
            wake = Some(now + Duration::from_millis(60));
            self.redraw();
        }
        let idx = self.active;
        let due = self.tabs.get(idx).and_then(|t| t.next_js).is_some_and(|at| at <= now);
        if due {
            let next = self.tabs[idx].page.as_mut().and_then(|p| p.js.as_mut()).and_then(|js| js.tick());
            self.tabs[idx].next_js = next.map(|ms| now + Duration::from_millis(ms.max(4.0) as u64));
            if self.after_js(idx) {
                self.redraw();
            }
        }
        if let Some(at) = self.tabs.get(self.active).and_then(|t| t.next_js) {
            wake = Some(wake.map_or(at, |w| w.min(at)));
        }
        match wake {
            Some(at) => el.set_control_flow(ControlFlow::WaitUntil(at)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

pub fn run(initial: Vec<String>, js_enabled: bool) {
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().expect("إنشاء حلقة الأحداث");
    let proxy = event_loop.create_proxy();
    let wake_proxy = proxy.clone();
    crate::js::set_waker(Box::new(move || {
        let _ = wake_proxy.send_event(UserEvent::JsNet);
    }));
    let mut app = App::new(proxy, initial, js_enabled);
    event_loop.run_app(&mut app).expect("تشغيل التطبيق");
}
