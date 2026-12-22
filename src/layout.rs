//! محرك التخطيط: يحوّل DOM + الأنماط إلى قائمة عناصر قابلة للرسم.
//! يدعم: block flow، الهوامش المنهارة، inline مع التفاف النص (Unicode/BiDi عبر cosmic-text)،
//! القوائم، الجداول، flexbox (صف) وgrid (أعمدة)، والاتجاه RTL.

use crate::css::{Color, Len, Pseudo};
use crate::dom::{self, Node};
use crate::style::*;
use cosmic_text::{
    Align as CAlign, Attrs, Buffer, Color as CColor, Family as CFamily, FontSystem, Metrics, Shaping,
    Style as CStyle, UnderlineStyle, Weight, Wrap,
};
use crate::net::DecodedImage;
use markup5ever_rcdom::{NodeData, RcDom};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub struct BgImg {
    pub px: Rc<Vec<u32>>,
    pub w: u32,
    pub h: u32,
    pub ox: f32,
    pub oy: f32,
    pub repeat: bool,
}

pub struct BoxItem {
    pub alpha: f32,
    pub bg_img: Option<BgImg>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub bg: Color,
    pub borders: [(f32, Color); 4], // أعلى، يمين، أسفل، يسار
    pub radius: f32,
}

pub struct TextItem {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub buf: Buffer,
    pub color: Color,
}

pub struct ImageItem {
    pub alpha: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub px: Rc<Vec<u32>>, // ARGB غير مضروب مسبقًا، بحجم العرض النهائي
    pub link: Option<usize>,
    pub radius: f32,
    pub node: Option<Node>,
}

pub enum Item {
    Box(BoxItem),
    Text(TextItem),
    Image(ImageItem),
}

pub struct Control {
    pub node: Node,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub font_px: f32,
}

pub struct Region {
    pub fixed: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub node: Node,
}

pub struct Layout {
    pub controls: Vec<Control>,
    pub item_fixed: Vec<bool>,
    pub clip_of: Vec<Option<[f32; 4]>>,
    pub regions: Vec<Region>,
    pub inline_nodes: Vec<Node>,
    pub items: Vec<Item>,
    pub height: f32,
    pub canvas_bg: Color,
    pub links: Vec<String>,
    pub title: Option<String>,
    pub anchors: HashMap<String, f32>,
}

// ───────────────────────── الأجزاء المتتابعة (inline) ─────────────────────────

#[derive(Clone, PartialEq)]
struct SpanAttr {
    color: Color,
    weight: u16,
    italic: bool,
    family: Family,
    font_name: Option<Rc<str>>,
    size: f32,
    line_height: f32,
    underline: bool,
    strike: bool,
    link: Option<usize>,
    inl: Option<usize>,
    lh_px: Option<f32>,
}

fn span_attr(st: &Style, link: Option<usize>, inl: Option<usize>) -> SpanAttr {
    SpanAttr {
        color: if st.invisible { Color::TRANSPARENT } else { fade(st.color, st.opacity) },
        weight: st.weight,
        italic: st.italic,
        family: st.family,
        font_name: st.font_name.clone(),
        size: st.font_size,
        line_height: st.line_height,
        underline: st.underline,
        strike: st.strike,
        link,
        inl,
        lh_px: None,
    }
}

struct Run {
    text: String,
    spans: Vec<(usize, usize, SpanAttr)>,
    last_space: bool,
}

impl Run {
    fn new() -> Run {
        Run { text: String::new(), spans: Vec::new(), last_space: true }
    }

    fn push_str(&mut self, s: &str, a: &SpanAttr) {
        if s.is_empty() {
            return;
        }
        let st = self.text.len();
        self.text.push_str(s);
        let en = self.text.len();
        if let Some(last) = self.spans.last_mut() {
            if last.2 == *a && last.1 == st {
                last.1 = en;
                return;
            }
        }
        self.spans.push((st, en, a.clone()));
    }

    fn push_text(&mut self, raw: &str, st: &Style, link: Option<usize>, inl: Option<usize>) {
        let a = span_attr(st, link, inl);
        let mut cap_next = self.last_space;
        let mut s = String::with_capacity(raw.len());
        for ch in raw.chars() {
            if st.font_name.is_none() && ('\u{e000}'..='\u{f8ff}').contains(&ch) {
                continue; // أيقونات الخطوط المخصصة (غير مدعومة): لا نرسم مربعات فارغة
            }
            match st.transform {
                Transform::Upper => s.extend(ch.to_uppercase()),
                Transform::Lower => s.extend(ch.to_lowercase()),
                Transform::Capital => {
                    if cap_next && ch.is_alphabetic() {
                        s.extend(ch.to_uppercase());
                    } else {
                        s.push(ch);
                    }
                    cap_next = ch.is_whitespace();
                }
                Transform::None => s.push(ch),
            }
        }
        if st.pre {
            let s = s.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
            self.last_space = s.ends_with(['\n', ' ']);
            self.push_str(&s, &a);
            return;
        }
        let mut out = String::with_capacity(s.len());
        for ch in s.chars() {
            if ch.is_whitespace() && ch != '\u{a0}' {
                if !self.last_space {
                    out.push(' ');
                    self.last_space = true;
                }
            } else {
                out.push(ch);
                self.last_space = false;
            }
        }
        self.push_str(&out, &a);
    }

    /// يضيف كائنًا مضمّنًا (صورة) كمسافات غير قابلة للكسر بعرضه التقريبي.
    fn push_obj(&mut self, count: usize, st: &Style, link: Option<usize>, inl: usize, line_px: f32) {
        let mut a = span_attr(st, link, Some(inl));
        a.lh_px = Some(line_px);
        a.underline = false;
        a.strike = false;
        self.last_space = false;
        let s: String = std::iter::repeat('\u{a0}').take(count.max(1)).collect();
        self.push_str(&s, &a);
    }

    fn trim_trailing_spaces(&mut self) {
        while self.text.ends_with(' ') {
            self.text.pop();
            if let Some(last) = self.spans.last_mut() {
                last.1 = last.1.saturating_sub(1);
                if last.1 <= last.0 {
                    self.spans.pop();
                }
            }
        }
    }

    fn push_break(&mut self, st: &Style) {
        self.trim_trailing_spaces();
        let a = self.spans.last().map(|s| s.2.clone()).unwrap_or_else(|| span_attr(st, None, None));
        self.push_str("\n", &a);
        self.last_space = true;
    }

    fn visible(&self) -> bool {
        self.text.chars().any(|c| !c.is_whitespace() || c == '\u{a0}')
    }

    fn finish(&mut self) {
        self.trim_trailing_spaces();
        if self.text.ends_with('\n') {
            self.text.pop();
            if let Some(last) = self.spans.last_mut() {
                last.1 = last.1.saturating_sub(1);
                if last.1 <= last.0 {
                    self.spans.pop();
                }
            }
        }
    }
}

enum Piece {
    Text { text: String, st: Rc<Style>, link: Option<usize>, inl: Option<usize> },
    Break,
    Block { node: Node, st: Rc<Style>, link: Option<usize> },
    Image { node: Node, st: Rc<Style>, link: Option<usize>, img: Arc<DecodedImage> },
    InlineBlock { node: Node, st: Rc<Style>, link: Option<usize> },
}

#[allow(dead_code)]
enum RowKind {
    Img { img: Arc<DecodedImage>, radius: f32, fit: ObjectFit },
    Block { st: Rc<Style>, bw: f32, mt: f32, mb: f32 },
}

#[allow(dead_code)]
struct RowItem {
    node: Node,
    kind: RowKind,
    w: f32,
    h: f32,
    link: Option<usize>,
    valign: VAlign,
}

enum ObjKind {
    Img { img: Arc<DecodedImage>, radius: f32, fit: ObjectFit },
    Block { st: Rc<Style>, bw: f32, mt: f32 },
}

struct ObjInfo {
    node: Node,
    kind: ObjKind,
    w: f32,
    h: f32,
    link: Option<usize>,
    valign: VAlign,
}

struct FloatRect {
    left: bool,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

struct AbsPending {
    order: u32,
    node: Node,
    st: Rc<Style>,
    sx: f32,
    sy: f32,
    fixed: bool,
    link: Option<usize>,
}

struct AbsFrame {
    x: f32,
    y: f32,
    w: f32,
    pending: Vec<AbsPending>,
}

#[derive(Clone, Copy)]
struct Mark {
    i: usize,
    r: usize,
}

struct BlockOut {
    h: f32,
    mb: f32,
    box_idx: Option<usize>,
}

enum Child {
    Node(Node, Rc<Style>),
    Text(String, Rc<Style>),
}

fn collapse(a: f32, b: f32) -> f32 {
    if a >= 0.0 && b >= 0.0 {
        a.max(b)
    } else if a <= 0.0 && b <= 0.0 {
        a.min(b)
    } else {
        a + b
    }
}

fn alpha_name(mut n: usize, upper: bool) -> String {
    let base = if upper { b'A' } else { b'a' };
    let mut s = Vec::new();
    loop {
        s.push(base + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

pub struct Ctx<'a> {
    fs: &'a mut FontSystem,
    scale: f32,
    cascade: &'a Cascade,
    base: String,
    vw: f32,
    vh: f32,
    styles: HashMap<usize, Rc<Style>>,
    items: Vec<Item>,
    links: Vec<String>,
    anchors: HashMap<String, f32>,
    regions: Vec<Region>,
    inline_nodes: Vec<Node>,
    inline_styles: Vec<Rc<Style>>,
    inline_parent: Vec<Option<usize>>,
    any_inline_deco: bool,
    images: &'a HashMap<String, Arc<DecodedImage>>,
    img_cache: HashMap<(usize, u32, u32, u8), Rc<Vec<u32>>>,
    floats: Vec<FloatRect>,
    abs_frames: Vec<AbsFrame>,
    fixed_ranges: Vec<(usize, usize)>,
    clips: Vec<(usize, usize, [f32; 4])>,
    cb_height: Option<f32>,
    cur_alpha: f32,
    item_keys: Vec<(i32, u32)>,
    cur_key: (i32, u32),
    order_counter: u32,
    pending_order: Option<u32>,
    svg_cache: HashMap<usize, Option<Arc<DecodedImage>>>,
    controls: Vec<Control>,
    objs: HashMap<usize, ObjInfo>,
    nbsp_adv: HashMap<u8, f32>,
}

impl<'a> Ctx<'a> {
    fn img_for(&self, node: &Node) -> Option<Arc<DecodedImage>> {
        let src = dom::image_src(node)?;
        let key = crate::net::image_key(&self.base, &src)?;
        self.images.get(&key).cloned()
    }

    fn image_size(&self, node: &Node, st: &Style, img: &DecodedImage, avail: f32) -> (f32, f32) {
        let s = self.scale;
        let iw = img.w as f32 / img.density * s;
        let ih = img.h as f32 / img.density * s;
        let attr_len = |name: &str, base: f32| -> Option<f32> {
            let v = dom::attr(node, name)?;
            let v = v.trim();
            if let Some(p) = v.strip_suffix('%') {
                p.trim().parse::<f32>().ok().map(|x| x / 100.0 * base)
            } else {
                v.trim_end_matches("px").trim().parse::<f32>().ok().map(|x| x * s)
            }
        };
        let w_spec = st.width.as_ref().map(|l| self.px(l, st, avail)).or_else(|| attr_len("width", avail));
        let h_spec = st
            .height
            .as_ref()
            .filter(|l| l.pct == 0.0)
            .map(|l| self.px(l, st, 0.0))
            .or_else(|| attr_len("height", 0.0));
        let (mut w, mut h) = match (w_spec, h_spec) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * ih / iw),
            (None, Some(h)) => (h * iw / ih, h),
            (None, None) => (iw, ih),
        };
        let mut maxw = avail;
        if let Some(l) = &st.max_width {
            maxw = maxw.min(self.px(l, st, avail));
        }
        if w > maxw && w > 0.0 {
            h = h * maxw / w;
            w = maxw;
        }
        (w.max(1.0), h.max(1.0))
    }

    fn scaled_pixels(&mut self, img: &Arc<DecodedImage>, dw: u32, dh: u32, fit: ObjectFit) -> Rc<Vec<u32>> {
        let key = (Arc::as_ptr(img) as usize, dw, dh, fit as u8);
        if let Some(v) = self.img_cache.get(&key) {
            return v.clone();
        }
        let mut out = vec![0u32; (dw * dh) as usize];
        let (sw, sh) = match fit {
            ObjectFit::Fill => (dw, dh),
            ObjectFit::Cover => {
                let k = (dw as f32 / img.w as f32).max(dh as f32 / img.h as f32);
                (((img.w as f32 * k).ceil() as u32).max(1), ((img.h as f32 * k).ceil() as u32).max(1))
            }
            ObjectFit::Contain => {
                let k = (dw as f32 / img.w as f32).min(dh as f32 / img.h as f32);
                (((img.w as f32 * k).round() as u32).max(1), ((img.h as f32 * k).round() as u32).max(1))
            }
        };
        let resized = if sw == img.w && sh == img.h {
            None
        } else {
            image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(img.w, img.h, &img.rgba[..])
                .map(|buf| image::imageops::resize(&buf, sw, sh, image::imageops::FilterType::Triangle))
        };
        let data: &[u8] = match &resized {
            Some(r) => r.as_raw().as_slice(),
            None => &img.rgba[..],
        };
        if data.len() == (sw * sh * 4) as usize {
            let ox = (dw as i32 - sw as i32) / 2;
            let oy = (dh as i32 - sh as i32) / 2;
            for y in 0..dh as i32 {
                let sy = y - oy;
                if sy < 0 || sy >= sh as i32 {
                    continue;
                }
                for x in 0..dw as i32 {
                    let sx = x - ox;
                    if sx < 0 || sx >= sw as i32 {
                        continue;
                    }
                    let c = &data[((sy as u32 * sw + sx as u32) * 4) as usize..][..4];
                    out[(y as u32 * dw + x as u32) as usize] = ((c[3] as u32) << 24) | ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32;
                }
            }
        }
        let rc = Rc::new(out);
        self.img_cache.insert(key, rc.clone());
        rc
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_image(&mut self, img: &Arc<DecodedImage>, x: f32, y: f32, w: f32, h: f32, radius: f32, link: Option<usize>, node: Option<Node>, fit: ObjectFit) {
        let dw = w.round().max(1.0) as u32;
        let dh = h.round().max(1.0) as u32;
        let px = self.scaled_pixels(img, dw, dh, fit);
        self.push_item(Item::Image(ImageItem { alpha: self.cur_alpha, x, y, w: dw as f32, h: dh as f32, px, link, radius, node }));
    }

    fn px(&self, l: &Len, st: &Style, base: f32) -> f32 {
        let s = self.scale;
        l.px * s + l.pct * base / 100.0 + l.em * st.font_size * s + l.rem * 16.0 * s + l.vw * self.vw / 100.0 + l.vh * self.vh / 100.0
    }

    fn style(&mut self, node: &Node, parent: &Rc<Style>) -> Rc<Style> {
        let key = Rc::as_ptr(node) as usize;
        if let Some(s) = self.styles.get(&key) {
            return s.clone();
        }
        let st = Rc::new(self.cascade.compute(node, parent));
        self.styles.insert(key, st.clone());
        st
    }

    fn margins(&self, st: &Style, base: f32) -> (f32, f32, f32, f32) {
        let m = |i: usize| if st.margin_auto[i] { 0.0 } else { self.px(&st.margin[i], st, base) };
        (m(0), m(1), m(2), m(3))
    }

    fn pads(&self, st: &Style, base: f32) -> [f32; 4] {
        let mut p = [0.0; 4];
        for i in 0..4 {
            p[i] = self.px(&st.padding[i], st, base).max(0.0);
        }
        p
    }

    fn borders(&self, st: &Style) -> [f32; 4] {
        let mut b = [0.0; 4];
        for i in 0..4 {
            if st.border_w[i] > 0.0 {
                b[i] = (st.border_w[i] * self.scale).max(1.0).round();
            }
        }
        b
    }

    fn add_link(&mut self, href: &str) -> Option<usize> {
        let u = crate::net::resolve(&self.base, href)?;
        self.links.push(u);
        Some(self.links.len() - 1)
    }

    // ───── تفريغ العقد إلى أجزاء ─────

    /// النص المعروض داخل عنصر التحكم، وهل هو placeholder.
    fn control_text(&self, n: &Node, k: Ctl) -> (String, bool) {
        let nb = "\u{a0}".to_string();
        match k {
            Ctl::Text => {
                let v = dom::attr(n, "value").unwrap_or_default();
                if !v.is_empty() {
                    return (v, false);
                }
                let ph = dom::attr(n, "placeholder").unwrap_or_default();
                if !ph.is_empty() { (ph, true) } else { (nb, false) }
            }
            Ctl::Password => {
                let v = dom::attr(n, "value").unwrap_or_default();
                if !v.is_empty() {
                    return ("•".repeat(v.chars().count()), false);
                }
                let ph = dom::attr(n, "placeholder").unwrap_or_default();
                if !ph.is_empty() { (ph, true) } else { (nb, false) }
            }
            Ctl::Textarea => {
                let v = dom::text_content(n);
                if !v.is_empty() {
                    return (v, false);
                }
                let ph = dom::attr(n, "placeholder").unwrap_or_default();
                if !ph.is_empty() { (ph, true) } else { (nb, false) }
            }
            Ctl::Button => {
                let t = dom::attr(n, "type").unwrap_or_default().to_ascii_lowercase();
                let v = dom::attr(n, "value").unwrap_or_default();
                if !v.is_empty() {
                    (v, false)
                } else {
                    (match t.as_str() { "reset" => "Reset", "file" => "Choose file", "image" => "Submit", "button" => "Button", _ => "Submit" }.to_string(), false)
                }
            }
            Ctl::Check => (if dom::attr(n, "checked").is_some() { "✓".to_string() } else { nb }, false),
            Ctl::Radio => (if dom::attr(n, "checked").is_some() { "●".to_string() } else { nb }, false),
            Ctl::Select => {
                let mut text = String::new();
                let mut first = None;
                dom::walk(n, &mut |c| {
                    if dom::tag(c) == Some("option") {
                        let t = dom::text_content(c).trim().to_string();
                        if first.is_none() {
                            first = Some(t.clone());
                        }
                        if dom::attr(c, "selected").is_some() && text.is_empty() {
                            text = t;
                        }
                    }
                });
                if text.is_empty() {
                    text = first.unwrap_or_default();
                }
                (format!("{} ▾", text), false)
            }
        }
    }

    fn control_intrinsic_w(&self, n: &Node, st: &Style, k: Ctl) -> Option<f32> {
        let ch = 0.52 * st.font_size * self.scale;
        match k {
            Ctl::Text | Ctl::Password => {
                let size = dom::attr(n, "size").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(20.0).max(1.0);
                Some(size * ch)
            }
            Ctl::Textarea => {
                let cols = dom::attr(n, "cols").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(20.0).max(1.0);
                Some(cols * ch)
            }
            _ => None,
        }
    }

    fn push_inline(&mut self, node: &Node, st: &Rc<Style>, parent: Option<usize>) -> usize {
        let idx = self.inline_nodes.len();
        self.inline_nodes.push(node.clone());
        self.inline_styles.push(st.clone());
        self.inline_parent.push(parent);
        if st.bg.a > 0 || st.border_w.iter().any(|b| *b > 0.0) {
            self.any_inline_deco = true;
        }
        idx
    }

    /// صورة العنصر المستبدل: <img> أو <svg> مضمّن.
    fn replaced_image(&mut self, node: &Node, st: &Rc<Style>) -> Option<Arc<DecodedImage>> {
        match dom::tag(node) {
            Some("img") => self.img_for(node),
            Some("svg") => self.svg_for(node, st),
            _ => None,
        }
    }

    fn svg_for(&mut self, node: &Node, st: &Rc<Style>) -> Option<Arc<DecodedImage>> {
        let key = Rc::as_ptr(node) as usize;
        if let Some(c) = self.svg_cache.get(&key) {
            return c.clone();
        }
        let num = |n: &str| dom::attr(node, n).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok());
        let hidden = num("width") == Some(0.0) || num("height") == Some(0.0) || st.width.as_ref().is_some_and(|l| l.px == 0.0 && l.pct == 0.0 && l.em == 0.0 && l.rem == 0.0 && l.vw == 0.0);
        let img = if hidden {
            None
        } else {
            let mut src = dom::outer_html(node);
            if !src.contains("xmlns=") {
                src = src.replacen("<svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"", 1);
            }
            let c = format!("rgb({},{},{})", st.color.r, st.color.g, st.color.b);
            src = src.replace("currentColor", &c).replace("currentcolor", &c);
            let fb = (num("width").unwrap_or(24.0), num("height").unwrap_or(24.0));
            crate::net::rasterize_svg(src.as_bytes(), Some(fb)).map(Arc::new)
        };
        self.svg_cache.insert(key, img.clone());
        img
    }

    fn emit_pseudo(&mut self, el: &Node, pst: &Rc<Style>, which: Pseudo, link: Option<usize>, inl: Option<usize>, out: &mut Vec<Piece>) {
        if !self.cascade.has_pseudo {
            return;
        }
        let Some(ps) = self.cascade.compute_pseudo(el, pst, which) else { return };
        if ps.display == Display::None {
            return;
        }
        let mut text = String::new();
        if let Some(parts) = &ps.content {
            for p in parts {
                match p {
                    ContentPart::Str(s) => text.push_str(s),
                    ContentPart::Attr(a) => text.push_str(&dom::attr(el, a).unwrap_or_default()),
                }
            }
        }
        let ps = Rc::new(ps);
        if ps.is_block_level() || ps.display == Display::InlineBlock {
            let n = dom::synthetic(&text);
            self.styles.insert(Rc::as_ptr(&n) as usize, ps.clone());
            if ps.display == Display::InlineBlock {
                out.push(Piece::InlineBlock { node: n, st: ps, link });
            } else {
                out.push(Piece::Block { node: n, st: ps, link });
            }
        } else if !text.is_empty() {
            out.push(Piece::Text { text, st: ps, link, inl });
        }
    }

    fn flatten(&mut self, parent: &Node, pst: &Rc<Style>, link: Option<usize>, inl: Option<usize>, out: &mut Vec<Piece>) {
        if let Some(k) = control_kind(parent) {
            let (text, ph) = self.control_text(parent, k);
            let mut g = (**pst).clone();
            if ph {
                g.color = Color::rgb(0x75, 0x75, 0x75);
            }
            if k == Ctl::Textarea {
                g.pre = true;
            }
            g.nowrap = k != Ctl::Textarea;
            out.push(Piece::Text { text, st: Rc::new(g), link, inl });
            return;
        }
        let ptag = dom::tag(parent).unwrap_or("").to_string();
        let allow_pseudo = !matches!(ptag.as_str(), "img" | "br" | "input" | "hr" | "svg" | "textarea" | "select" | "wbr");
        if allow_pseudo {
            self.emit_pseudo(parent, pst, Pseudo::Before, link, inl, out);
        }
        for child in dom::children(parent) {
            match &child.data {
                NodeData::Text { contents } => {
                    out.push(Piece::Text { text: contents.borrow().to_string(), st: pst.clone(), link, inl });
                }
                NodeData::Element { .. } => {
                    let st = self.style(&child, pst);
                    if st.display == Display::None {
                        continue;
                    }
                    let tag = dom::tag(&child).unwrap_or("").to_string();
                    if tag == "br" {
                        out.push(Piece::Break);
                        continue;
                    }
                    if tag == "wbr" {
                        continue;
                    }
                    if tag == "img" || tag == "svg" {
                        if let Some(img) = self.replaced_image(&child, &st) {
                            if st.is_block_level() {
                                out.push(Piece::Block { node: child.clone(), st: st.clone(), link });
                            } else {
                                out.push(Piece::Image { node: child.clone(), st: st.clone(), link, img });
                            }
                            continue;
                        }
                        if tag == "svg" {
                            continue;
                        }
                        let alt = dom::attr(&child, "alt").unwrap_or_default();
                        if !alt.trim().is_empty() {
                            let mut g = (*st).clone();
                            g.color = Color::rgb(0x70, 0x70, 0x70);
                            g.italic = true;
                            out.push(Piece::Text { text: format!("[{}]", alt.trim()), st: Rc::new(g), link, inl });
                        }
                        continue;
                    }
                    if st.is_block_level() {
                        out.push(Piece::Block { node: child.clone(), st, link });
                        continue;
                    }
                    let mut l = link;
                    if tag == "a" {
                        if let Some(h) = dom::attr(&child, "href") {
                            l = self.add_link(&h).or(link);
                        }
                    }
                    if st.display == Display::InlineBlock {
                        out.push(Piece::InlineBlock { node: child.clone(), st, link: l });
                        continue;
                    }
                    let is_button = tag == "button";
                    let idx = self.push_inline(&child, &st, inl);
                    if is_button {
                        out.push(Piece::Text { text: "[ ".into(), st: st.clone(), link: l, inl: Some(idx) });
                    }
                    self.flatten(&child, &st, l, Some(idx), out);
                    if is_button {
                        out.push(Piece::Text { text: " ]".into(), st: st.clone(), link: l, inl: Some(idx) });
                    }
                }
                _ => {}
            }
        }
        if allow_pseudo {
            self.emit_pseudo(parent, pst, Pseudo::After, link, inl, out);
        }
    }

    // ───── النصوص ─────

    fn make_buffer(&mut self, run: &Run, st: &Style, width: Option<f32>) -> Buffer {
        let size = st.font_size * self.scale;
        let metrics = Metrics::new(size, size * st.line_height);
        let mut buf = Buffer::new(self.fs, metrics);
        buf.set_size(width, None);
        buf.set_wrap(if st.nowrap { Wrap::None } else { Wrap::WordOrGlyph });
        let default_attrs = Attrs::new().family(cfam(st.family)).color(ccolor(st.color));
        let scale = self.scale;
        let spans = run.spans.iter().map(|(a, b, sa)| {
            let mut at = Attrs::new()
                .family(match &sa.font_name {
                    Some(n) => CFamily::Name(n),
                    None => cfam(sa.family),
                })
                .weight(Weight(sa.weight))
                .color(ccolor(sa.color))
                .metadata(sa.link.map_or(0, |l| l + 1) | (sa.inl.map_or(0, |i| i + 1) << 32));
            if sa.italic {
                at = at.style(CStyle::Italic);
            }
            if sa.underline {
                at = at.underline(UnderlineStyle::Single);
            }
            if sa.strike {
                at = at.strikethrough();
            }
            if let Some(lh) = sa.lh_px {
                at = at.metrics(Metrics::new(sa.size * scale, lh));
            } else if (sa.size - st.font_size).abs() > 0.01 || (sa.line_height - st.line_height).abs() > 0.01 {
                at = at.metrics(Metrics::new(sa.size * scale, sa.size * scale * sa.line_height));
            }
            (&run.text[*a..*b], at)
        });
        let align = match (st.align, st.rtl) {
            (Align::Left, _) => Some(CAlign::Left),
            (Align::Right, _) => Some(CAlign::Right),
            (Align::Center, _) => Some(CAlign::Center),
            (Align::Justify, _) => Some(CAlign::Justified),
            (Align::Auto, true) => Some(CAlign::Right),
            _ => None,
        };
        buf.set_rich_text(spans, &default_attrs, Shaping::Advanced, align);
        buf.shape_until_scroll(self.fs, false);
        buf
    }

    fn buffer_size(buf: &Buffer) -> (f32, f32) {
        let mut h = 0.0f32;
        let mut w = 0.0f32;
        for run in buf.layout_runs() {
            h = h.max(run.line_top + run.line_height);
            w = w.max(run.line_w);
        }
        (w, h)
    }

    /// عرض NBSP كنسبة من حجم الخط (يُقاس مرة لكل عائلة).
    fn nbsp_ratio(&mut self, st: &Style) -> f32 {
        let key = st.family as u8;
        if let Some(v) = self.nbsp_adv.get(&key) {
            return *v;
        }
        let mut run = Run::new();
        let mut a = span_attr(st, None, None);
        a.size = 100.0;
        run.push_str(&"\u{a0}".repeat(10), &a);
        let mut g = st.clone();
        g.font_size = 100.0 / self.scale.max(0.01);
        g.nowrap = true;
        let buf = self.make_buffer(&run, &g, None);
        let w = Self::buffer_size(&buf).0 / 10.0 / (100.0 * 1.0);
        let r = if w > 0.02 { w } else { 0.27 };
        self.nbsp_adv.insert(key, r);
        r
    }

    fn obj_spaces(&mut self, ist: &Rc<Style>, w: f32, h: f32) -> (usize, f32) {
        let ratio = self.nbsp_ratio(ist);
        let adv = (ratio * ist.font_size * self.scale).max(1.0);
        let count = (w / adv).ceil().max(1.0) as usize;
        let line_px = (h + 2.0 * self.scale).max(ist.font_size * ist.line_height * self.scale);
        (count, line_px)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_push_obj(&mut self, run: &mut Run, n: &Node, ist: &Rc<Style>, link: Option<usize>, inl_parent: Option<usize>, img: Arc<DecodedImage>, avail_w: f32) {
        let (iw, ih) = self.image_size(n, ist, &img, avail_w);
        let (count, line_px) = self.obj_spaces(ist, iw, ih);
        let idx = self.push_inline(n, ist, inl_parent);
        self.objs.insert(idx, ObjInfo { node: n.clone(), kind: ObjKind::Img { img, radius: ist.radius * self.scale, fit: ist.object_fit }, w: iw, h: ih, link, valign: ist.valign });
        run.push_obj(count, ist, link, idx, line_px);
    }

    /// يقيس ارتفاع صندوق بتخطيطه مؤقتًا ثم يلغي أثره.
    fn measure_block_h(&mut self, node: &Node, st: &Rc<Style>, bw: f32, cw: f32) -> f32 {
        let m = self.mark();
        let (nclips, nctl, nfix, nfl) = (self.clips.len(), self.controls.len(), self.fixed_ranges.len(), self.floats.len());
        let pend: Vec<usize> = self.abs_frames.iter().map(|f| f.pending.len()).collect();
        let out = self.layout_block(node, st, 0.0, 0.0, cw, None, Some(bw));
        self.items.truncate(m.i);
        self.item_keys.truncate(m.i);
        self.regions.truncate(m.r);
        self.clips.truncate(nclips);
        self.controls.truncate(nctl);
        self.fixed_ranges.truncate(nfix);
        self.floats.truncate(nfl);
        for (f, n) in self.abs_frames.iter_mut().zip(pend) {
            f.pending.truncate(n);
        }
        out.h
    }

    #[allow(clippy::too_many_arguments)]
    fn run_push_block(&mut self, run: &mut Run, n: &Node, ist: &Rc<Style>, link: Option<usize>, inl_parent: Option<usize>, avail_w: f32) {
        let item = self.make_inline_block(n, ist, avail_w, link);
        let RowKind::Block { bw, mt, mb, .. } = &item.kind else { return };
        let (bw, mt, mb) = (*bw, *mt, *mb);
        let h = self.measure_block_h(n, ist, bw, item.w);
        let outer_h = mt + h + mb;
        let (count, line_px) = self.obj_spaces(ist, item.w, outer_h);
        let idx = self.push_inline(n, ist, inl_parent);
        self.objs.insert(idx, ObjInfo { node: n.clone(), kind: ObjKind::Block { st: ist.clone(), bw, mt }, w: item.w, h: outer_h, link, valign: ist.valign });
        run.push_obj(count, ist, link, idx, line_px);
    }

    fn emit_objs(&mut self, buf: &Buffer, x: f32, y: f32) {
        if self.objs.is_empty() {
            return;
        }
        let mut found: Vec<(usize, f32, f32, f32)> = Vec::new();
        for run in buf.layout_runs() {
            let mut seen: Vec<usize> = Vec::new();
            for g in run.glyphs {
                let m = g.metadata >> 32;
                if m == 0 || seen.contains(&(m - 1)) {
                    continue;
                }
                if let Some(o) = self.objs.get(&(m - 1)) {
                    seen.push(m - 1);
                    let gx = run.glyphs.iter().filter(|q| q.metadata >> 32 == m).map(|q| q.x).fold(f32::MAX, f32::min);
                    let gy = match o.valign {
                        VAlign::Top => run.line_top,
                        VAlign::Bottom => run.line_top + run.line_height - o.h,
                        _ => run.line_top + (run.line_height - o.h) / 2.0,
                    };
                    found.push((m - 1, gx, gy, o.w));
                }
            }
        }
        for (idx, gx, gy, _w) in found {
            let (node, link, w, h) = {
                let o = &self.objs[&idx];
                (o.node.clone(), o.link, o.w, o.h)
            };
            let kind = match &self.objs[&idx].kind {
                ObjKind::Img { img, radius, fit } => (Some((img.clone(), *radius, *fit)), None),
                ObjKind::Block { st, bw, mt } => (None, Some((st.clone(), *bw, *mt))),
            };
            match kind {
                (Some((img, radius, fit)), _) => self.emit_image(&img, x + gx, y + gy, w, h, radius, link, Some(node), fit),
                (_, Some((st, bw, mt))) => {
                    self.layout_block(&node, &st, x + gx, y + gy + mt, w, link, Some(bw));
                }
                _ => {}
            }
        }
    }

    fn emit_inline_boxes(&mut self, buf: &Buffer, x: f32, y: f32) {
        if !self.any_inline_deco {
            return;
        }
        let mut boxes: Vec<BoxItem> = Vec::new();
        for run in buf.layout_runs() {
            let mut spans: std::collections::BTreeMap<usize, (f32, f32)> = std::collections::BTreeMap::new();
            for g in run.glyphs {
                let m = g.metadata >> 32;
                if m == 0 {
                    continue;
                }
                let mut cur = Some(m - 1);
                while let Some(i) = cur {
                    let s = &self.inline_styles[i];
                    if !self.objs.contains_key(&i) && (s.bg.a > 0 || s.border_w.iter().any(|b| *b > 0.0)) {
                        let e = spans.entry(i).or_insert((g.x, g.x + g.w));
                        e.0 = e.0.min(g.x);
                        e.1 = e.1.max(g.x + g.w);
                    }
                    cur = self.inline_parent[i];
                }
            }
            for (i, (x0, x1)) in spans {
                let s = self.inline_styles[i].clone();
                let pl = self.px(&s.padding[3], &s, 0.0).max(0.0);
                let pr = self.px(&s.padding[1], &s, 0.0).max(0.0);
                let pt = self.px(&s.padding[0], &s, 0.0).max(0.0);
                let pb = self.px(&s.padding[2], &s, 0.0).max(0.0);
                let bw = self.borders(&s);
                let mut borders = [(0.0, Color::BLACK); 4];
                for k in 0..4 {
                    borders[k] = (bw[k], s.border_c[k]);
                }
                boxes.push(BoxItem {
                    alpha: 1.0,
                    bg_img: None,
                    x: x + x0 - pl - bw[3],
                    y: y + run.line_top - pt - bw[0],
                    w: x1 - x0 + pl + pr + bw[1] + bw[3],
                    h: run.line_height + pt + pb + bw[0] + bw[2],
                    bg: if s.invisible { Color::TRANSPARENT } else { fade(s.bg, s.opacity) },
                    borders,
                    radius: s.radius * self.scale,
                });
            }
        }
        for b in boxes {
            self.push_item(Item::Box(b));
        }
    }

    fn emit_run(&mut self, run: &mut Run, st: &Style, x: f32, y: f32, w: f32) -> f32 {
        run.finish();
        if !run.visible() {
            return 0.0;
        }
        let buf = self.make_buffer(run, st, Some(w.max(1.0)));
        let (_, h) = Self::buffer_size(&buf);
        self.emit_inline_boxes(&buf, x, y);
        self.emit_objs(&buf, x, y);
        self.push_item(Item::Text(TextItem { x, y, w, h, buf, color: fade(st.color, st.opacity) }));
        h
    }

    fn measure_run(&mut self, run: &mut Run, st: &Style) -> f32 {
        run.finish();
        if !run.visible() {
            return 0.0;
        }
        let buf = self.make_buffer(run, st, None);
        Self::buffer_size(&buf).0.ceil() + 1.0
    }

    // ───── التدفق العمودي ─────

    fn push_item(&mut self, it: Item) {
        self.items.push(it);
        self.item_keys.push(self.cur_key);
    }

    fn mark(&self) -> Mark {
        Mark { i: self.items.len(), r: self.regions.len() }
    }

    /// يزيح كل ما أُضيف منذ العلامة `m` (حتى النهاية الحالية).
    fn shift_since(&mut self, m: Mark, dx: f32, dy: f32) {
        let end = self.mark();
        self.shift_between(m, end, dx, dy);
    }

    fn shift_between(&mut self, a: Mark, b: Mark, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        for it in &mut self.items[a.i..b.i] {
            match it {
                Item::Box(bx) => {
                    bx.x += dx;
                    bx.y += dy;
                }
                Item::Text(t) => {
                    t.x += dx;
                    t.y += dy;
                }
                Item::Image(i) => {
                    i.x += dx;
                    i.y += dy;
                }
            }
        }
        for r in &mut self.regions[a.r..b.r] {
            r.x += dx;
            r.y += dy;
        }
        for c in &mut self.clips {
            if c.0 >= a.i && c.1 <= b.i {
                c.2[0] += dx;
                c.2[1] += dy;
            }
        }
        for fr in &mut self.fixed_ranges {
            let _ = fr;
        }
    }

    /// المساحة الأفقية المتاحة عند ارتفاع معيّن بعد استبعاد العناصر العائمة.
    fn avail(&self, y: f32, h: f32, x0: f32, x1: f32) -> (f32, f32) {
        let (mut l, mut r) = (x0, x1);
        for f in &self.floats {
            if f.y1 > y && f.y0 < y + h {
                if f.left {
                    l = l.max(f.x1);
                } else {
                    r = r.min(f.x0);
                }
            }
        }
        (l, r)
    }

    fn is_bfc_style(st: &Style) -> bool {
        st.clip || matches!(st.display, Display::Flex | Display::Grid | Display::Table | Display::TableCell | Display::InlineBlock)
    }

    fn defer_abs(&mut self, node: &Node, st: &Rc<Style>, sx: f32, sy: f32, link: Option<usize>) {
        let fixed = st.position == Position::Fixed;
        self.order_counter += 1;
        let p = AbsPending { order: self.order_counter, node: node.clone(), st: st.clone(), sx, sy, fixed, link };
        if fixed || self.abs_frames.len() == 1 {
            self.abs_frames[0].pending.push(p);
        } else if let Some(f) = self.abs_frames.last_mut() {
            f.pending.push(p);
        }
    }

    fn defer_abs_children(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32) {
        for child in dom::children(node) {
            if dom::is_element(&child) {
                let cs = self.style(&child, st);
                if cs.display != Display::None && matches!(cs.position, Position::Absolute | Position::Fixed) {
                    self.defer_abs(&child, &cs, x, y, None);
                }
            }
        }
    }

    fn layout_abs(&mut self, p: AbsPending, cb: (f32, f32, f32, f32)) {
        let st = p.st.clone();
        let (cbx, cby, cbw, cbh) = cb;
        let (_mt, mr, mb, ml) = self.margins(&st, cbw);
        let mt = if st.margin_auto[0] { 0.0 } else { self.px(&st.margin[0], &st, cbw) };
        let pad = self.pads(&st, cbw);
        let bwid = self.borders(&st);
        let extra_h = pad[1] + pad[3] + bwid[1] + bwid[3];
        let off = |this: &Self, i: usize, base: f32| st.offs[i].as_ref().map(|l| this.px(l, &st, base));
        let (top, right, bottom, left) = (off(self, 0, cbh), off(self, 1, cbw), off(self, 2, cbh), off(self, 3, cbw));
        let conv = |v: f32| if st.border_box { v } else { v + extra_h };
        let mut bw_box = if let Some(l) = &st.width {
            conv(self.px(l, &st, cbw))
        } else if let (Some(l), Some(r)) = (left, right) {
            (cbw - l - r - ml - mr).max(0.0)
        } else {
            let nat = self.max_content(&p.node, &st);
            nat.min((cbw - left.unwrap_or(0.0) - right.unwrap_or(0.0) - ml - mr).max(20.0))
        };
        if let Some(l) = &st.max_width {
            bw_box = bw_box.min(conv(self.px(l, &st, cbw)));
        }
        if let Some(l) = &st.min_width {
            bw_box = bw_box.max(conv(self.px(l, &st, cbw)));
        }
        let x = if let Some(l) = left {
            cbx + l + ml
        } else if let Some(r) = right {
            cbx + cbw - r - mr - bw_box
        } else {
            p.sx + ml
        };
        let y0 = if let Some(t) = top {
            cby + t + mt
        } else if bottom.is_some() {
            cby
        } else {
            p.sy + mt
        };
        let mark = self.mark();
        self.pending_order = Some(p.order);
        self.cb_height = Some(cbh);
        let out = self.layout_block(&p.node, &st, x - ml, y0, bw_box + ml + mr, p.link, Some(bw_box));
        self.cb_height = None;
        if top.is_none() {
            if let Some(b) = bottom {
                let yf = cby + cbh - b - mb - out.h;
                self.shift_since(mark, 0.0, yf - y0);
            }
        }
        if p.fixed {
            self.fixed_ranges.push((mark.i, self.items.len()));
            for r in &mut self.regions[mark.r..] {
                r.fixed = true;
            }
            let nctl = self.controls.len();
            let _ = nctl;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place_float(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32, w: f32, link: Option<usize>) {
        let (mt, mr, mb, ml) = self.margins(st, w);
        let pad = self.pads(st, w);
        let bwid = self.borders(st);
        let extra_h = pad[1] + pad[3] + bwid[1] + bwid[3];
        let conv = |v: f32| if st.border_box { v } else { v + extra_h };
        let mut bw_box = match &st.width {
            Some(l) => conv(self.px(l, st, w)),
            None => {
                let nat = self.max_content(node, st);
                nat.min((w - ml - mr).max(1.0))
            }
        };
        if let Some(l) = &st.max_width {
            bw_box = bw_box.min(conv(self.px(l, st, w)));
        }
        let need = bw_box + ml + mr;
        let left = st.float == Float::Left;
        let mut fy = y;
        for _ in 0..60 {
            let (lx, rx) = self.avail(fy, 1.0, x, x + w);
            let overlapping = self.floats.iter().any(|f| f.y1 > fy && f.y0 < fy + 1.0);
            if rx - lx >= need - 0.5 || !overlapping {
                break;
            }
            let nb = self.floats.iter().filter(|f| f.y1 > fy && f.y0 < fy + 1.0).map(|f| f.y1).fold(f32::MAX, f32::min);
            if nb <= fy || nb == f32::MAX {
                break;
            }
            fy = nb;
        }
        let (lx, rx) = self.avail(fy, 1.0, x, x + w);
        let fx = if left { lx } else { (rx - need).max(x) };
        let out = self.layout_block(node, st, fx, fy + mt, need, link, Some(bw_box));
        self.floats.push(FloatRect { left, x0: fx, y0: fy, x1: fx + need, y1: fy + mt + out.h + mb });
    }

    fn make_inline_block(&mut self, n: &Node, ist: &Rc<Style>, avail_w: f32, link: Option<usize>) -> RowItem {
        let (mt, mr, mb, ml) = self.margins(ist, avail_w);
        let pad = self.pads(ist, avail_w);
        let bwid = self.borders(ist);
        let extra_h = pad[1] + pad[3] + bwid[1] + bwid[3];
        let conv = |v: f32| if ist.border_box { v } else { v + extra_h };
        let mut bw_box = match &ist.width {
            Some(l) => conv(self.px(l, ist, avail_w)),
            None => {
                let nat = self.max_content(n, ist);
                nat.min((avail_w - ml - mr).max(1.0))
            }
        };
        if let Some(l) = &ist.max_width {
            bw_box = bw_box.min(conv(self.px(l, ist, avail_w)));
        }
        RowItem { node: n.clone(), kind: RowKind::Block { st: ist.clone(), bw: bw_box, mt, mb }, w: bw_box + ml + mr, h: 0.0, link, valign: ist.valign }
    }

    fn layout_flow(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32, w: f32, link: Option<usize>) -> (f32, f32) {
        let mut pieces = Vec::new();
        self.flatten(node, st, link, None, &mut pieces);
        let mut run = Run::new();
        let mut cursor = 0.0f32;
        let mut pending = 0.0f32;
        for p in pieces {
            match p {
                Piece::Text { text, st: ps, link: l, inl } => run.push_text(&text, &ps, l, inl),
                Piece::Break => run.push_break(st),
                Piece::Image { node: n, st: ist, link: l, img } => {
                    self.run_push_obj(&mut run, &n, &ist, l, None, img, w);
                }
                Piece::InlineBlock { node: n, st: ist, link: l } => {
                    self.run_push_block(&mut run, &n, &ist, l, None, w);
                }
                Piece::Block { node: n, st: bst, link: l } => {
                    self.flush(&mut run, st, x, y, w, &mut cursor, &mut pending);
                    if matches!(bst.position, Position::Absolute | Position::Fixed) {
                        let (sx, sy) = (x, y + cursor + pending);
                        self.defer_abs(&n, &bst, sx, sy, l);
                        continue;
                    }
                    if bst.clear != Clear::None {
                        let top = y + cursor + pending;
                        let mut b = top;
                        for f in &self.floats {
                            if (bst.clear == Clear::Both || (bst.clear == Clear::Left && f.left) || (bst.clear == Clear::Right && !f.left)) && f.y1 > b {
                                b = f.y1;
                            }
                        }
                        if b > top {
                            cursor = b - y;
                            pending = 0.0;
                        }
                    }
                    if bst.float != Float::None {
                        let top = y + cursor + pending;
                        self.place_float(&n, &bst, x, top, w, l);
                        continue;
                    }
                    let (mt, _, _, _) = self.margins(&bst, w);
                    let gap = collapse(pending, mt);
                    let top = y + cursor + gap;
                    let (mut bx, mut bwid) = (x, w);
                    if !self.floats.is_empty() && Self::is_bfc_style(&bst) {
                        let (lx, rx) = self.avail(top, 1.0, x, x + w);
                        bx = lx;
                        bwid = (rx - lx).max(1.0);
                    }
                    let out = self.layout_block(&n, &bst, bx, top, bwid, l, None);
                    cursor += gap + out.h;
                    pending = out.mb;
                }
            }
        }
        self.flush(&mut run, st, x, y, w, &mut cursor, &mut pending);
        (cursor, pending)
    }

    #[allow(clippy::too_many_arguments)]
    fn flush(&mut self, run: &mut Run, st: &Rc<Style>, x: f32, y: f32, w: f32, cursor: &mut f32, pending: &mut f32) {
        if run.visible() {
            let mut top = y + *cursor + *pending;
            let line_h = st.font_size * st.line_height * self.scale;
            let (mut lx, mut rx) = (x, x + w);
            if !self.floats.is_empty() {
                let min_w = (w * 0.3).min(120.0 * self.scale).max(24.0 * self.scale);
                for _ in 0..40 {
                    (lx, rx) = self.avail(top, line_h, x, x + w);
                    if rx - lx >= min_w || (lx == x && rx == x + w) {
                        break;
                    }
                    let nb = self.floats.iter().filter(|f| f.y1 > top && f.y0 < top + line_h).map(|f| f.y1).fold(f32::MAX, f32::min);
                    if nb == f32::MAX || nb <= top {
                        break;
                    }
                    top = nb;
                }
            }
            let h = self.emit_run(run, st, lx, top, (rx - lx).max(1.0));
            *cursor = top + h - y;
            *pending = 0.0;
        }
        *run = Run::new();
    }

    // ───── الصناديق ─────

    fn make_bg(&mut self, img: &Arc<DecodedImage>, st: &Style, pw: f32, ph: f32) -> Option<BgImg> {
        if pw < 1.0 || ph < 1.0 {
            return None;
        }
        let s = self.scale;
        let nw = img.w as f32 / img.density * s;
        let nh = img.h as f32 / img.density * s;
        let k = match st.bg_size {
            BgSize::Cover => (pw / nw).max(ph / nh),
            BgSize::Contain => (pw / nw).min(ph / nh),
            BgSize::Full => pw / nw,
            BgSize::Auto => 1.0,
        };
        let (dw, dh) = (nw * k, nh * k);
        if dw < 1.0 || dh < 1.0 || dw * dh > 25_000_000.0 {
            return None;
        }
        let (iw, ih) = (dw.round() as u32, dh.round() as u32);
        let px = self.scaled_pixels(img, iw, ih, ObjectFit::Fill);
        let repeat = st.bg_repeat && st.bg_size == BgSize::Auto;
        Some(BgImg { px, w: iw, h: ih, ox: (pw - dw) * st.bg_pos.0, oy: (ph - dh) * st.bg_pos.1, repeat })
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_block(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32, cw: f32, link: Option<usize>, forced_w: Option<f32>) -> BlockOut {
        let mark = self.mark();
        let cb_height = self.cb_height.take();
        let prev_key = self.cur_key;
        if st.position != Position::Static {
            let order = self.pending_order.take().unwrap_or_else(|| {
                self.order_counter += 1;
                self.order_counter
            });
            let layer = if st.z_index > 0 { 1 + st.z_index } else if st.z_index < 0 { st.z_index } else { 1 };
            self.cur_key = (layer, order);
        }
        let prev_alpha = self.cur_alpha;
        self.cur_alpha = st.opacity;
        let out = self.layout_block_inner(node, st, x, y, cw, link, forced_w, mark, cb_height);
        self.cur_alpha = prev_alpha;
        self.cur_key = prev_key;
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_block_inner(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32, cw: f32, link: Option<usize>, forced_w: Option<f32>, mark: Mark, cb_height: Option<f32>) -> BlockOut {
        if matches!(dom::tag(node), Some("img") | Some("svg")) {
            if let Some(img) = self.replaced_image(node, st) {
                let (_, mr, mb, ml) = self.margins(st, cw);
                let avail = forced_w.unwrap_or((cw - ml - mr).max(1.0));
                let (iw, ih) = self.image_size(node, st, &img, avail);
                let mut bx = x + ml;
                if st.margin_auto[3] && st.margin_auto[1] && cw > iw {
                    bx = x + (cw - iw) / 2.0;
                } else if st.rtl && cw > iw && forced_w.is_none() && st.align == Align::Auto {
                    bx = x + cw - iw - mr;
                }
                self.emit_image(&img, bx, y, iw, ih, st.radius * self.scale, link, Some(node.clone()), st.object_fit);
                return BlockOut { h: ih, mb, box_idx: None };
            }
        }
        let (_, mr, mb, ml) = self.margins(st, cw);
        let pad = self.pads(st, cw);
        let bw = self.borders(st);
        let extra_h = pad[1] + pad[3] + bw[1] + bw[3];
        let extra_top = pad[0] + bw[0];
        let extra_bot = pad[2] + bw[2];

        let mut bx = x + ml;
        let total_w;
        if let Some(fw) = forced_w {
            total_w = fw.max(extra_h);
        } else {
            let avail = (cw - ml - mr).max(0.0);
            let conv = |v: f32| if st.border_box { v - extra_h } else { v };
            let mut content = match &st.width {
                Some(l) => conv(self.px(l, st, cw)),
                None => avail - extra_h,
            };
            if st.width.is_none() && control_kind(node).is_some() {
                let nat = self.max_content(node, st);
                content = (nat.min(avail) - extra_h).max(0.0);
            }
            if st.width.is_none() && st.display == Display::Table {
                let nat = self.max_content(node, st);
                content = (nat.min(avail) - extra_h).max(0.0);
            }
            if let Some(l) = &st.max_width {
                content = content.min(conv(self.px(l, st, cw)));
            }
            if let Some(l) = &st.min_width {
                content = content.max(conv(self.px(l, st, cw)));
            }
            content = content.max(0.0);
            total_w = content + extra_h;
            let free = cw - total_w - ml - mr;
            if free > 0.0 {
                match (st.margin_auto[3], st.margin_auto[1]) {
                    (true, true) => bx = x + ml + free / 2.0,
                    (true, false) => bx = x + ml + free,
                    (false, true) => {}
                    (false, false) => {
                        if st.rtl && st.width.is_some() {
                            bx = x + ml + free;
                        }
                    }
                }
            }
        }
        let content_w = (total_w - extra_h).max(0.0);
        let cx = bx + bw[3] + pad[3];
        let cy = y + extra_top;

        if let Some(id) = dom::attr(node, "id") {
            self.anchors.entry(id).or_insert(y);
        }

        let needs_box = (st.bg.a > 0 && !st.invisible) || bw.iter().any(|b| *b > 0.0) || st.bg_image.is_some();
        let box_idx = if needs_box {
            self.push_item(Item::Box(BoxItem { alpha: 1.0, bg_img: None, x: bx, y, w: total_w, h: 0.0, bg: Color::TRANSPARENT, borders: [(0.0, Color::BLACK); 4], radius: 0.0 }));
            Some(self.items.len() - 1)
        } else {
            None
        };

        let positioned = st.position != Position::Static;
        let bfc = forced_w.is_some()
            || st.float != Float::None
            || matches!(st.position, Position::Absolute | Position::Fixed)
            || Self::is_bfc_style(st);
        if positioned {
            self.abs_frames.push(AbsFrame { x: bx + bw[3], y: y + bw[0], w: total_w - bw[1] - bw[3], pending: Vec::new() });
        }
        let saved_floats = if bfc { Some(std::mem::take(&mut self.floats)) } else { None };

        let (mut h_content, mut trailing) = match st.display {
            Display::Flex => {
                self.defer_abs_children(node, st, cx, cy);
                (self.layout_flex(node, st, cx, cy, content_w, link), 0.0)
            }
            Display::Grid => {
                self.defer_abs_children(node, st, cx, cy);
                (self.layout_grid(node, st, cx, cy, content_w, link), 0.0)
            }
            Display::Table => (self.layout_table(node, st, cx, cy, content_w, link), 0.0),
            _ => self.layout_flow(node, st, cx, cy, content_w, link),
        };

        if let Some(sv) = saved_floats {
            let float_bottom = self.floats.iter().map(|f| f.y1).fold(f32::MIN, f32::max);
            self.floats = sv;
            h_content += trailing;
            trailing = 0.0;
            if float_bottom > f32::MIN && float_bottom - cy > h_content {
                h_content = float_bottom - cy;
            }
        }

        if st.display == Display::ListItem && st.list != ListType::None {
            self.emit_marker(node, st, cx, cy, content_w);
        }

        let explicit_h = st.height.as_ref().and_then(|l| {
            let v = if l.pct == 0.0 { Some(self.px(l, st, 0.0)) } else { cb_height.map(|b| self.px(l, st, b)) };
            v.map(|v| if st.border_box { (v - extra_top - extra_bot).max(0.0) } else { v.max(0.0) })
        });
        let mut mb_eff = mb;
        if let Some(eh) = explicit_h {
            h_content = eh;
        } else if extra_bot == 0.0 {
            mb_eff = collapse(mb, trailing);
        } else {
            h_content += trailing;
        }
        if let Some(l) = st.min_height.as_ref().filter(|l| l.pct == 0.0) {
            let mh = self.px(l, st, 0.0);
            let mh = if st.border_box { mh - extra_top - extra_bot } else { mh };
            h_content = h_content.max(mh);
        }
        if let Some(l) = st.max_height.as_ref().filter(|l| l.pct == 0.0) {
            let mh = self.px(l, st, 0.0);
            let mh = if st.border_box { mh - extra_top - extra_bot } else { mh };
            h_content = h_content.min(mh.max(0.0));
        }
        if dom::tag(node) == Some("textarea") && st.height.is_none() {
            let rows = dom::attr(node, "rows").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(2.0).max(1.0);
            h_content = h_content.max(rows * st.font_size * st.line_height * self.scale);
        }
        if control_kind(node).is_some() {
            self.controls.push(Control { node: node.clone(), x: cx, y: cy, w: content_w, h: h_content, font_px: st.font_size * self.scale });
        }
        let h = extra_top + h_content + extra_bot;

        if positioned {
            if let Some(frame) = self.abs_frames.pop() {
                let cbp = (frame.x, frame.y, frame.w, h - bw[0] - bw[2]);
                for p in frame.pending {
                    self.layout_abs(p, cbp);
                }
            }
        }
        if st.clip && st.display != Display::Table {
            self.clips.push((mark.i, self.items.len(), [bx + bw[3], y + bw[0], total_w - bw[1] - bw[3], h - bw[0] - bw[2]]));
        }

        if let Some(i) = box_idx {
            let bgi = match &st.bg_image {
                Some(url) => match self.images.get(url).cloned() {
                    Some(img) => self.make_bg(&img, st, total_w - bw[1] - bw[3], h - bw[0] - bw[2]),
                    None => None,
                },
                None => None,
            };
            if let Item::Box(b) = &mut self.items[i] {
                b.h = h;
                b.bg_img = bgi;
                if !st.invisible {
                    b.bg = fade(st.bg, st.opacity);
                    for k in 0..4 {
                        b.borders[k] = (bw[k], fade(st.border_c[k], st.opacity));
                    }
                }
                b.alpha = st.opacity;
                b.radius = st.radius * self.scale;
            }
        }
        self.regions.push(Region { fixed: false, x: bx, y, w: total_w, h, node: node.clone() });

        // إزاحة relative و transform: translate
        let (mut dx, mut dy) = (0.0f32, 0.0f32);
        if st.position == Position::Relative {
            if let Some(l) = &st.offs[3] {
                dx = self.px(l, st, cw);
            } else if let Some(r) = &st.offs[1] {
                dx = -self.px(r, st, cw);
            }
            if let Some(t) = &st.offs[0] {
                dy = self.px(t, st, 0.0);
            } else if let Some(b) = &st.offs[2] {
                dy = -self.px(b, st, 0.0);
            }
        }
        if let Some((tx, ty)) = &st.translate {
            dx += self.px(tx, st, total_w);
            dy += self.px(ty, st, h);
        }
        self.shift_since(mark, dx, dy);
        BlockOut { h, mb: mb_eff, box_idx }
    }

    fn emit_marker(&mut self, node: &Node, st: &Rc<Style>, cx: f32, cy: f32, cw: f32) {
        let idx = {
            let mut n = 0usize;
            let mut cur = dom::prev_element_sibling(node);
            while let Some(p) = cur {
                if dom::tag(&p) == Some("li") {
                    n += 1;
                }
                cur = dom::prev_element_sibling(&p);
            }
            n
        };
        let start = dom::parent(node)
            .filter(|p| dom::tag(p) == Some("ol"))
            .and_then(|p| dom::attr(&p, "start"))
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(1);
        let text = match st.list {
            ListType::Disc => "•".to_string(),
            ListType::Circle => "◦".to_string(),
            ListType::Square => "▪".to_string(),
            ListType::Decimal => format!("{}.", start + idx as i64),
            ListType::LowerAlpha => format!("{}.", alpha_name(idx, false)),
            ListType::UpperAlpha => format!("{}.", alpha_name(idx, true)),
            ListType::None => return,
        };
        let mut run = Run::new();
        let mut g = (**st).clone();
        g.underline = false;
        g.strike = false;
        g.nowrap = true;
        g.align = Align::Auto;
        run.push_text(&text, &g, None, None);
        run.finish();
        let buf = self.make_buffer(&run, &g, None);
        let (mw, mh) = Self::buffer_size(&buf);
        let gap = 0.35 * st.font_size * self.scale;
        let mx = if st.rtl { cx + cw + gap } else { cx - mw - gap };
        self.push_item(Item::Text(TextItem { x: mx, y: cy, w: mw, h: mh, buf, color: fade(st.color, st.opacity) }));
    }

    // ───── القياس (max-content) ─────

    fn max_content(&mut self, node: &Node, st: &Rc<Style>) -> f32 {
        if matches!(dom::tag(node), Some("img") | Some("svg")) {
            if let Some(img) = self.replaced_image(node, st) {
                return self.image_size(node, st, &img, 1.0e6).0;
            }
        }
        let pad = self.pads(st, 0.0);
        let bw = self.borders(st);
        let extra = pad[1] + pad[3] + bw[1] + bw[3];
        if st.width.as_ref().map_or(true, |l| l.pct > 0.0) {
            if let Some(k) = control_kind(node) {
                if let Some(w) = self.control_intrinsic_w(node, st, k) {
                    return w + extra;
                }
            }
        }
        if let Some(l) = st.width.as_ref().filter(|l| l.pct == 0.0 && l.vw == 0.0) {
            let v = self.px(l, st, 0.0);
            return if st.border_box { v } else { v + extra };
        }
        let inner = match st.display {
            Display::Flex if !st.flex_col => {
                let items = self.collect_children(node, st);
                let gap = self.px(&st.gap_col, st, 0.0);
                let mut sum = 0.0;
                for (i, c) in items.iter().enumerate() {
                    sum += self.child_outer_max(c);
                    if i > 0 {
                        sum += gap;
                    }
                }
                sum
            }
            Display::Table => {
                let rows = self.table_rows(node, st);
                let cols = self.table_natural_cols(&rows);
                cols.iter().sum()
            }
            _ => self.flow_max_content(node, st),
        };
        inner + extra
    }

    fn min_content(&mut self, node: &Node, st: &Rc<Style>) -> f32 {
        let pad = self.pads(st, 0.0);
        let bw = self.borders(st);
        let extra = pad[1] + pad[3] + bw[1] + bw[3];
        if let Some(k) = control_kind(node) {
            return match self.control_intrinsic_w(node, st, k) {
                Some(w) => w + extra,
                None => self.max_content(node, st),
            };
        }
        if matches!(dom::tag(node), Some("img") | Some("svg")) {
            return self.max_content(node, st);
        }
        if let Some(l) = st.width.as_ref().filter(|l| l.pct == 0.0 && l.vw == 0.0) {
            let v = self.px(l, st, 0.0);
            return if st.border_box { v } else { v + extra };
        }
        let inner = match st.display {
            Display::Flex if !st.flex_col => {
                let kids = self.collect_children(node, st);
                let mut sum = 0.0f32;
                let mut mx = 0.0f32;
                for k in &kids {
                    let v = match k {
                        Child::Node(n, cs) => {
                            let (_, mr, _, ml) = self.margins(cs, 0.0);
                            self.min_content(n, cs) + ml + mr
                        }
                        Child::Text(..) => self.child_outer_max(k),
                    };
                    sum += v;
                    mx = mx.max(v);
                }
                if st.wrap { mx } else { sum }
            }
            Display::Table | Display::Grid => (self.max_content(node, st) - extra).max(0.0),
            _ => self.flow_min_content(node, st),
        };
        inner + extra
    }

    fn flow_min_content(&mut self, node: &Node, st: &Rc<Style>) -> f32 {
        let mut pieces = Vec::new();
        self.flatten(node, st, None, None, &mut pieces);
        let mut best = 0.0f32;
        let mut run = Run::new();
        for p in pieces {
            match p {
                Piece::Text { text, st: ps, link, inl } => run.push_text(&text, &ps, link, inl),
                Piece::Break => {}
                Piece::Image { node: n, st: ist, link, img } => self.run_push_obj(&mut run, &n, &ist, link, None, img, 1.0e6),
                Piece::InlineBlock { node: n, st: bst, link } => {
                    let item = self.make_inline_block(&n, &bst, 1.0e6, link);
                    let (count, line_px) = self.obj_spaces(&bst, item.w, 0.0);
                    let idx = self.push_inline(&n, &bst, None);
                    run.push_obj(count, &bst, link, idx, line_px);
                }
                Piece::Block { node: n, st: bst, .. } => {
                    let (_, mr, _, ml) = self.margins(&bst, 0.0);
                    best = best.max(self.min_content(&n, &bst) + ml + mr);
                }
            }
        }
        run.finish();
        if run.visible() {
            let mut toks: Vec<&str> = run.text.split(' ').filter(|t| !t.is_empty()).collect();
            toks.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));
            for t in toks.into_iter().take(3) {
                let mut r = Run::new();
                let a = span_attr(st, None, None);
                r.push_str(t, &a);
                best = best.max(self.measure_run(&mut r, st));
            }
        }
        best
    }

    fn child_outer_max(&mut self, c: &Child) -> f32 {
        match c {
            Child::Node(n, cs) => {
                let (_, mr, _, ml) = self.margins(cs, 0.0);
                self.max_content(n, cs) + ml + mr
            }
            Child::Text(t, cs) => {
                let mut run = Run::new();
                run.push_text(t, cs, None, None);
                self.measure_run(&mut run, cs)
            }
        }
    }

    fn flow_max_content(&mut self, node: &Node, st: &Rc<Style>) -> f32 {
        let mut pieces = Vec::new();
        self.flatten(node, st, None, None, &mut pieces);
        let mut best = 0.0f32;
        let mut rowsum = 0.0f32;
        let gap = 0.28 * st.font_size * self.scale;
        let mut run = Run::new();
        for p in pieces {
            match p {
                Piece::Text { text, st: ps, link, inl } => {
                    if !text.trim().is_empty() {
                        best = best.max(rowsum);
                        rowsum = 0.0;
                    }
                    run.push_text(&text, &ps, link, inl)
                }
                Piece::Break => {
                    best = best.max(self.measure_run(&mut run, st)).max(rowsum);
                    rowsum = 0.0;
                    run = Run::new();
                }
                Piece::Image { node: n, st: ist, link, img } => {
                    self.run_push_obj(&mut run, &n, &ist, link, None, img, 1.0e6);
                }
                Piece::InlineBlock { node: n, st: bst, link } => {
                    let item = self.make_inline_block(&n, &bst, 1.0e6, link);
                    let (count, line_px) = self.obj_spaces(&bst, item.w, 0.0);
                    let idx = self.push_inline(&n, &bst, None);
                    run.push_obj(count, &bst, link, idx, line_px);
                    let _ = (gap, &mut rowsum);
                }
                Piece::Block { node: n, st: bst, .. } => {
                    best = best.max(self.measure_run(&mut run, st)).max(rowsum);
                    rowsum = 0.0;
                    run = Run::new();
                    let (_, mr, _, ml) = self.margins(&bst, 0.0);
                    best = best.max(self.max_content(&n, &bst) + ml + mr);
                }
            }
        }
        best.max(self.measure_run(&mut run, st)).max(rowsum)
    }

    // ───── flex / grid / جداول ─────

    fn collect_children(&mut self, node: &Node, st: &Rc<Style>) -> Vec<Child> {
        let mut out = Vec::new();
        for child in dom::children(node) {
            match &child.data {
                NodeData::Text { contents } => {
                    let t = contents.borrow().to_string();
                    if !t.trim().is_empty() {
                        out.push(Child::Text(t, st.clone()));
                    }
                }
                NodeData::Element { .. } => {
                    let cs = self.style(&child, st);
                    if cs.display != Display::None && !matches!(cs.position, Position::Absolute | Position::Fixed) {
                        out.push(Child::Node(child.clone(), cs));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// يضع مجموعة عناصر في سطر واحد بإحداثيات أفقية محددة ويرجع ارتفاع السطر.
    #[allow(clippy::too_many_arguments)]
    fn place_line(&mut self, kids: &[&Child], xs: &[f32], ws: &[f32], y: f32, align: AlignItems, mirror: Option<(f32, f32)>, link: Option<usize>, cells: bool) -> f32 {
        struct Rec {
            from: Mark,
            to: Mark,
            outer: f32,
            mt: f32,
            mb: f32,
            box_idx: Option<usize>,
            stretch: bool,
            valign: VAlign,
        }
        let mut recs: Vec<Rec> = Vec::new();
        for (i, kid) in kids.iter().enumerate() {
            let from = self.mark();
            match kid {
                Child::Node(n, cs) => {
                    let (mt, mr, mb, ml) = self.margins(cs, ws[i]);
                    let out = self.layout_block(n, cs, xs[i], y + mt, ws[i], link, Some((ws[i] - ml - mr).max(0.0)));
                    recs.push(Rec { from, to: self.mark(), outer: mt + out.h + mb, mt, mb, box_idx: out.box_idx, stretch: cs.height.is_none(), valign: cs.valign });
                }
                Child::Text(t, cs) => {
                    let mut run = Run::new();
                    run.push_text(t, cs, None, None);
                    let h = self.emit_run(&mut run, cs, xs[i], y, ws[i]);
                    recs.push(Rec { from, to: self.mark(), outer: h, mt: 0.0, mb: 0.0, box_idx: None, stretch: false, valign: VAlign::Baseline });
                }
            }
        }
        let line_h = recs.iter().map(|r| r.outer).fold(0.0, f32::max);
        for r in &recs {
            let dy = if cells {
                match r.valign {
                    VAlign::Middle => (line_h - r.outer) / 2.0,
                    VAlign::Bottom => line_h - r.outer,
                    _ => 0.0,
                }
            } else {
                match align {
                    AlignItems::Center => (line_h - r.outer) / 2.0,
                    AlignItems::End => line_h - r.outer,
                    _ => 0.0,
                }
            };
            if dy != 0.0 {
                self.shift_between(r.from, r.to, 0.0, dy);
            }
            if (cells || align == AlignItems::Stretch) && r.stretch && dy == 0.0 {
                if let Some(bi) = r.box_idx {
                    if let Item::Box(b) = &mut self.items[bi] {
                        b.h = (line_h - r.mt - r.mb).max(b.h);
                    }
                }
            }
        }
        if let Some((x0, w0)) = mirror {
            for (i, r) in recs.iter().enumerate() {
                let new_x = x0 + w0 - (xs[i] - x0) - ws[i];
                let dx = new_x - xs[i];
                if dx.abs() > 0.01 {
                    self.shift_between(r.from, r.to, dx, 0.0);
                }
            }
        }
        line_h
    }

    fn layout_flex(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32, w: f32, link: Option<usize>) -> f32 {
        if st.flex_col {
            let (h, trailing) = self.layout_flow(node, st, x, y, w, link);
            return h + trailing;
        }
        let mut kids = self.collect_children(node, st);
        if st.flex_reverse {
            kids.reverse();
        }
        if kids.is_empty() {
            return 0.0;
        }
        let gap_c = self.px(&st.gap_col, st, w);
        let gap_r = self.px(&st.gap_row, st, w);
        // العرض الأساسي (يشمل الهوامش الأفقية) لكل عنصر
        let mut base = Vec::new();
        let mut grow = Vec::new();
        let mut shrink = Vec::new();
        let mut minw: Vec<f32> = Vec::new();
        for k in &kids {
            match k {
                Child::Node(n, cs) => {
                    let (_, mr, _, ml) = self.margins(cs, w);
                    let b = match &cs.basis {
                        Some(l) if l.px != 0.0 || l.pct != 0.0 || l.em != 0.0 => self.px(l, cs, w) + ml + mr,
                        Some(_) => ml + mr,
                        None => match &cs.width {
                            Some(l) => {
                                let v = self.px(l, cs, w);
                                let pad = self.pads(cs, w);
                                let bw = self.borders(cs);
                                (if cs.border_box { v } else { v + pad[1] + pad[3] + bw[1] + bw[3] }) + ml + mr
                            }
                            None => self.max_content(n, cs) + ml + mr,
                        },
                    };
                    let mut b = b;
                    {
                        let pad = self.pads(cs, w);
                        let bwid = self.borders(cs);
                        let ex = pad[1] + pad[3] + bwid[1] + bwid[3];
                        if let Some(l) = &cs.max_width {
                            let m = self.px(l, cs, w);
                            b = b.min((if cs.border_box { m } else { m + ex }) + ml + mr);
                        }
                        if let Some(l) = &cs.min_width {
                            let m = self.px(l, cs, w);
                            b = b.max((if cs.border_box { m } else { m + ex }) + ml + mr);
                        }
                    }
                    base.push(b.max(0.0));
                    grow.push(cs.grow);
                    shrink.push(cs.shrink);
                    let mut mn = self.min_content(n, cs) + ml + mr;
                    if let Some(l) = &cs.min_width {
                        let m = self.px(l, cs, w);
                        mn = mn.max(m + ml + mr);
                    }
                    if let Some(l) = &cs.width {
                        if l.pct == 0.0 && l.vw == 0.0 {
                            mn = mn.min(base[base.len() - 1]);
                        }
                    }
                    minw.push(mn.min(b.max(0.0)));
                }
                Child::Text(..) => {
                    let b = self.child_outer_max(k);
                    base.push(b);
                    grow.push(0.0);
                    shrink.push(1.0);
                    minw.push(b * 0.5);
                }
            }
        }
        // تقسيم إلى أسطر
        let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
        let mut used = 0.0;
        for i in 0..kids.len() {
            let need = base[i] + if lines.last().unwrap().is_empty() { 0.0 } else { gap_c };
            if st.wrap && !lines.last().unwrap().is_empty() && used + need > w + 0.5 {
                lines.push(Vec::new());
                used = 0.0;
            }
            let first = lines.last().unwrap().is_empty();
            used += base[i] + if first { 0.0 } else { gap_c };
            lines.last_mut().unwrap().push(i);
        }
        let mut cursor_y = 0.0;
        for (li, line) in lines.iter().enumerate() {
            let n = line.len();
            let sum_base: f32 = line.iter().map(|&i| base[i]).sum::<f32>() + gap_c * (n as f32 - 1.0);
            let free = w - sum_base;
            let mut widths: Vec<f32> = line.iter().map(|&i| base[i]).collect();
            let total_grow: f32 = line.iter().map(|&i| grow[i]).sum();
            let mut leftover = 0.0;
            if free > 0.0 {
                if total_grow > 0.0 {
                    for (j, &i) in line.iter().enumerate() {
                        widths[j] += free * grow[i] / total_grow;
                    }
                } else {
                    leftover = free;
                }
            } else if free < 0.0 {
                let mut frozen = vec![false; n];
                let gaps = gap_c * (n as f32 - 1.0);
                for _ in 0..=n {
                    let fixed: f32 = (0..n).filter(|j| frozen[*j]).map(|j| widths[j]).sum();
                    let unfrozen_base: f32 = (0..n).filter(|j| !frozen[*j]).map(|j| base[line[j]]).sum();
                    let free_left = w - gaps - fixed - unfrozen_base;
                    let total: f32 = (0..n).filter(|j| !frozen[*j]).map(|j| shrink[line[j]] * base[line[j]]).sum();
                    if total <= 0.0 || free_left >= 0.0 {
                        break;
                    }
                    let mut violated = false;
                    for j in 0..n {
                        if frozen[j] {
                            continue;
                        }
                        let i = line[j];
                        let t = base[i] + free_left * shrink[i] * base[i] / total;
                        if t < minw[i] {
                            widths[j] = minw[i];
                            frozen[j] = true;
                            violated = true;
                        } else {
                            widths[j] = t.max(0.0);
                        }
                    }
                    if !violated {
                        break;
                    }
                }
            }
            let (mut offset, mut spacing) = (0.0, 0.0);
            match st.justify {
                Justify::Start => {}
                Justify::End => offset = leftover,
                Justify::Center => offset = leftover / 2.0,
                Justify::Between => {
                    if n > 1 {
                        spacing = leftover / (n as f32 - 1.0)
                    }
                }
                Justify::Around => {
                    spacing = leftover / n as f32;
                    offset = spacing / 2.0;
                }
                Justify::Evenly => {
                    spacing = leftover / (n as f32 + 1.0);
                    offset = spacing;
                }
            }
            let autos: Vec<(bool, bool)> = line
                .iter()
                .map(|&i| match &kids[i] {
                    Child::Node(_, cs) => (cs.margin_auto[3], cs.margin_auto[1]),
                    _ => (false, false),
                })
                .collect();
            let n_auto: usize = autos.iter().map(|a| a.0 as usize + a.1 as usize).sum();
            let mut auto_each = 0.0;
            if leftover > 0.0 && n_auto > 0 {
                auto_each = leftover / n_auto as f32;
                offset = 0.0;
                spacing = 0.0;
            }
            let mut xs = Vec::new();
            let mut cur = x + offset;
            for (j, _) in line.iter().enumerate() {
                if autos[j].0 {
                    cur += auto_each;
                }
                xs.push(cur);
                cur += widths[j] + gap_c + spacing + if autos[j].1 { auto_each } else { 0.0 };
            }
            let refs: Vec<&Child> = line.iter().map(|&i| &kids[i]).collect();
            let lh = self.place_line(&refs, &xs, &widths, y + cursor_y, st.align_items, if st.rtl { Some((x, w)) } else { None }, link, false);
            cursor_y += lh;
            if li + 1 < lines.len() {
                cursor_y += gap_r;
            }
        }
        cursor_y
    }

    fn layout_grid(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32, w: f32, link: Option<usize>) -> f32 {
        let kids = self.collect_children(node, st);
        let gap_c = self.px(&st.gap_col, st, w);
        let gap_r = self.px(&st.gap_row, st, w);
        let cols: Vec<f32> = if let Some(minl) = &st.grid_auto_min {
            let min = self.px(minl, st, w).max(40.0);
            let n = (((w + gap_c) / (min + gap_c)).floor() as usize).max(1);
            vec![(w - gap_c * (n as f32 - 1.0)) / n as f32; n]
        } else if !st.grid_cols.is_empty() {
            let mut fixed = 0.0;
            let mut frs = 0.0;
            for t in &st.grid_cols {
                match t {
                    Track::Fr(f) => frs += f,
                    Track::Len(l) => fixed += self.px(l, st, w),
                }
            }
            let rest = (w - fixed - gap_c * (st.grid_cols.len() as f32 - 1.0)).max(0.0);
            st.grid_cols
                .iter()
                .map(|t| match t {
                    Track::Fr(f) => rest * f / frs.max(0.0001),
                    Track::Len(l) => self.px(l, st, w),
                })
                .collect()
        } else {
            vec![w]
        };
        let ncols = cols.len();
        let mut cursor_y = 0.0;
        let mut i = 0;
        while i < kids.len() {
            let end = (i + ncols).min(kids.len());
            let row: Vec<&Child> = kids[i..end].iter().collect();
            let mut xs = Vec::new();
            let mut cur = x;
            for c in cols.iter().take(row.len()) {
                xs.push(cur);
                cur += c + gap_c;
            }
            let ws: Vec<f32> = cols.iter().take(row.len()).copied().collect();
            let lh = self.place_line(&row, &xs, &ws, y + cursor_y, st.align_items, if st.rtl { Some((x, w)) } else { None }, link, false);
            cursor_y += lh;
            i = end;
            if i < kids.len() {
                cursor_y += gap_r;
            }
        }
        cursor_y
    }

    fn table_rows(&mut self, node: &Node, st: &Rc<Style>) -> Vec<Vec<(Node, Rc<Style>, usize)>> {
        let mut rows = Vec::new();
        for child in dom::children(node) {
            if !dom::is_element(&child) {
                continue;
            }
            let cs = self.style(&child, st);
            match cs.display {
                Display::None => {}
                Display::TableRow => {
                    let mut cells = Vec::new();
                    for c in dom::children(&child) {
                        if !dom::is_element(&c) {
                            continue;
                        }
                        let ccs = self.style(&c, &cs);
                        if ccs.display == Display::None {
                            continue;
                        }
                        let span = dom::attr(&c, "colspan").and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 50);
                        cells.push((c.clone(), ccs, span));
                    }
                    rows.push(cells);
                }
                _ => {
                    // thead/tbody/tfoot
                    let inner = self.table_rows(&child, &cs);
                    rows.extend(inner);
                }
            }
        }
        rows
    }

    fn table_natural_cols(&mut self, rows: &[Vec<(Node, Rc<Style>, usize)>]) -> Vec<f32> {
        let ncols = rows.iter().map(|r| r.iter().map(|c| c.2).sum::<usize>()).max().unwrap_or(0);
        let mut nat = vec![0.0f32; ncols];
        for r in rows {
            let mut col = 0;
            for (n, cs, span) in r {
                let (_, mr, _, ml) = self.margins(cs, 0.0);
                let wd = self.max_content(n, cs) + ml + mr;
                if *span == 1 {
                    nat[col] = nat[col].max(wd);
                }
                col += span;
            }
        }
        for r in rows {
            let mut col = 0;
            for (n, cs, span) in r {
                if *span > 1 {
                    let have: f32 = nat[col..(col + span).min(ncols)].iter().sum();
                    let wd = self.max_content(n, cs);
                    if wd > have {
                        let add = (wd - have) / *span as f32;
                        for c in col..(col + span).min(ncols) {
                            nat[c] += add;
                        }
                    }
                }
                col += span;
            }
        }
        nat
    }

    fn layout_table(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32, w: f32, link: Option<usize>) -> f32 {
        let rows = self.table_rows(node, st);
        if rows.is_empty() {
            let (h, t) = self.layout_flow(node, st, x, y, w, link);
            return h + t;
        }
        let nat = self.table_natural_cols(&rows);
        let ncols = nat.len();
        let sum: f32 = nat.iter().sum();
        let mut widths = nat.clone();
        if sum > 0.0 && sum <= w {
            let extra = w - sum;
            if st.width.is_some() || (w - sum) < 1.0 {
                for c in widths.iter_mut() {
                    *c += extra * (*c / sum);
                }
            }
        } else if sum > w {
            let share = w / ncols as f32;
            let mut rest = w;
            let mut flex_total = 0.0;
            for c in &nat {
                if *c <= share {
                    rest -= *c;
                } else {
                    flex_total += *c - share;
                }
            }
            for (i, c) in nat.iter().enumerate() {
                widths[i] = if *c <= share { *c } else { share + (rest - share * nat.iter().filter(|v| **v > share).count() as f32).max(0.0) * (*c - share) / flex_total.max(0.0001) };
            }
        }
        let mut cursor = 0.0;
        for (ri, r) in rows.iter().enumerate() {
            let mut kids = Vec::new();
            let mut xs = Vec::new();
            let mut ws = Vec::new();
            let mut col = 0;
            let mut cur = x;
            for (n, cs, span) in r {
                let cw: f32 = widths[col..(col + span).min(ncols)].iter().sum();
                let cs2 = if st.collapse {
                    let mut c = (**cs).clone();
                    if col + span < ncols {
                        c.border_w[1] = 0.0;
                    }
                    if ri + 1 < rows.len() {
                        c.border_w[2] = 0.0;
                    }
                    Rc::new(c)
                } else {
                    cs.clone()
                };
                kids.push(Child::Node(n.clone(), cs2));
                xs.push(cur);
                ws.push(cw);
                cur += cw;
                col += span;
            }
            let refs: Vec<&Child> = kids.iter().collect();
            let lh = self.place_line(&refs, &xs, &ws, y + cursor, AlignItems::Stretch, if st.rtl { Some((x, w)) } else { None }, link, true);
            cursor += lh;
        }
        cursor
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Ctl {
    Text,
    Password,
    Button,
    Check,
    Radio,
    Select,
    Textarea,
}

pub fn control_kind(n: &Node) -> Option<Ctl> {
    match dom::tag(n)? {
        "textarea" => Some(Ctl::Textarea),
        "select" => Some(Ctl::Select),
        "input" => {
            let t = dom::attr(n, "type").unwrap_or_default().to_ascii_lowercase();
            Some(match t.as_str() {
                "checkbox" => Ctl::Check,
                "radio" => Ctl::Radio,
                "submit" | "button" | "reset" | "file" | "image" => Ctl::Button,
                "password" => Ctl::Password,
                _ => Ctl::Text,
            })
        }
        _ => None,
    }
}

fn cfam(f: Family) -> CFamily<'static> {
    match f {
        Family::Sans => CFamily::SansSerif,
        Family::Serif => CFamily::Serif,
        Family::Mono => CFamily::Monospace,
    }
}

fn fade(c: Color, o: f32) -> Color {
    if o >= 0.999 {
        c
    } else {
        Color { a: (c.a as f32 * o.clamp(0.0, 1.0)).round() as u8, ..c }
    }
}

fn ccolor(c: Color) -> CColor {
    CColor::rgba(c.r, c.g, c.b, c.a)
}

/// نقطة الدخول: تخطيط مستند كامل بعرض `width` بكسل فعلي.
pub fn layout_document(fs: &mut FontSystem, dom: &RcDom, cascade: &Cascade, base: &str, width: f32, viewport_h: f32, scale: f32, images: &HashMap<String, Arc<DecodedImage>>) -> Layout {
    let mut ctx = Ctx {
        fs,
        scale,
        cascade,
        base: base.to_string(),
        vw: width,
        vh: viewport_h,
        styles: HashMap::new(),
        items: Vec::new(),
        links: Vec::new(),
        anchors: HashMap::new(),
        regions: Vec::new(),
        inline_nodes: Vec::new(),
        inline_styles: Vec::new(),
        inline_parent: Vec::new(),
        any_inline_deco: false,
        images,
        img_cache: HashMap::new(),
        floats: Vec::new(),
        abs_frames: vec![AbsFrame { x: 0.0, y: 0.0, w: width, pending: Vec::new() }],
        fixed_ranges: Vec::new(),
        clips: Vec::new(),
        cb_height: None,
        cur_alpha: 1.0,
        item_keys: Vec::new(),
        cur_key: (0, 0),
        order_counter: 0,
        pending_order: None,
        svg_cache: HashMap::new(),
        objs: HashMap::new(),
        controls: Vec::new(),
        nbsp_adv: HashMap::new(),
    };
    let title = dom::page_title(dom);
    let root = Rc::new(Style::default());
    let mut height = 0.0;
    let mut canvas_bg = Color::WHITE;
    if let (Some(html), Some(body)) = (dom::find_first(&dom.document, "html"), dom::find_first(&dom.document, "body")) {
        let st_html = ctx.style(&html, &root);
        let st_body = ctx.style(&body, &st_html);
        if st_html.bg.a > 0 {
            canvas_bg = st_html.bg;
        } else if st_body.bg.a > 0 {
            canvas_bg = st_body.bg;
        }
        let (mt, _, mb, _) = ctx.margins(&st_body, width);
        let out = ctx.layout_block(&body, &st_body, 0.0, mt, width, None, None);
        height = mt + out.h + mb.max(out.mb);
        // العناصر المطلقة المرتبطة بالمستند الأولي وبالنافذة
        let root_frame = ctx.abs_frames.remove(0);
        ctx.abs_frames.insert(0, AbsFrame { x: 0.0, y: 0.0, w: width, pending: Vec::new() });
        for p in root_frame.pending {
            ctx.layout_abs(p, (0.0, 0.0, width, viewport_h.max(height)));
        }
    }
    let n = ctx.items.len();
    let mut clip_of: Vec<Option<[f32; 4]>> = vec![None; n];
    for (from, to, r) in &ctx.clips {
        for slot in clip_of.iter_mut().take((*to).min(n)).skip(*from) {
            *slot = Some(match slot {
                None => *r,
                Some(old) => {
                    let x0 = old[0].max(r[0]);
                    let y0 = old[1].max(r[1]);
                    let x1 = (old[0] + old[2]).min(r[0] + r[2]);
                    let y1 = (old[1] + old[3]).min(r[1] + r[3]);
                    [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
                }
            });
        }
    }
    let mut fixed = vec![false; n];
    for (a, b) in &ctx.fixed_ranges {
        for f in fixed.iter_mut().take((*b).min(n)).skip(*a) {
            *f = true;
        }
    }
    // ترتيب الرسم: طبقات z السالبة، ثم التدفق العادي، ثم العناصر المموضعة بترتيب المستند
    let mut idx: Vec<usize> = (0..n).collect();
    let keys = ctx.item_keys.clone();
    idx.sort_by_key(|&i| keys[i]);
    let mut slots: Vec<Option<Item>> = ctx.items.into_iter().map(Some).collect();
    let items: Vec<Item> = idx.iter().map(|&i| slots[i].take().expect("عنصر مكرر")).collect();
    let clip_of: Vec<Option<[f32; 4]>> = idx.iter().map(|&i| clip_of[i]).collect();
    let item_fixed: Vec<bool> = idx.iter().map(|&i| fixed[i]).collect();
    Layout { controls: ctx.controls, item_fixed, clip_of, regions: ctx.regions, inline_nodes: ctx.inline_nodes, items, height, canvas_bg, links: ctx.links, title, anchors: ctx.anchors }
}

/// عنصر الرابط عند نقطة: `py` بإحداثيات المستند، و`pv` بإحداثيات النافذة (للعناصر الثابتة fixed).
pub fn link_at(layout: &Layout, px: f32, py: f32, pv: f32) -> Option<usize> {
    for (i, it) in layout.items.iter().enumerate().rev() {
        let py = if is_fixed(layout, i) { pv } else { py };
        if let Item::Image(im) = it {
            if im.link.is_some() && px >= im.x && px <= im.x + im.w && py >= im.y && py <= im.y + im.h {
                return im.link;
            }
        }
        if let Item::Text(t) = it {
            if px < t.x || px > t.x + t.w || py < t.y || py > t.y + t.h {
                continue;
            }
            let lx = px - t.x;
            let ly = py - t.y;
            for run in t.buf.layout_runs() {
                if ly >= run.line_top && ly < run.line_top + run.line_height {
                    for g in run.glyphs {
                        let l = g.metadata & 0xFFFF_FFFF;
                        if lx >= g.x && lx <= g.x + g.w && l > 0 {
                            return Some(l - 1);
                        }
                    }
                }
            }
        }
    }
    None
}

fn is_fixed(layout: &Layout, i: usize) -> bool {
    layout.item_fixed.get(i).copied().unwrap_or(false)
}

/// العقدة تحت النقطة: صورة، ثم عنصر inline، ثم أعمق صندوق.
pub fn hit_node(layout: &Layout, px: f32, py: f32, pv: f32) -> Option<Node> {
    for (i, it) in layout.items.iter().enumerate().rev() {
        let py = if is_fixed(layout, i) { pv } else { py };
        match it {
            Item::Image(im) if px >= im.x && px <= im.x + im.w && py >= im.y && py <= im.y + im.h => {
                if let Some(n) = &im.node {
                    return Some(n.clone());
                }
            }
            Item::Text(t) if px >= t.x && px <= t.x + t.w && py >= t.y && py <= t.y + t.h => {
                let (lx, ly) = (px - t.x, py - t.y);
                for run in t.buf.layout_runs() {
                    if ly >= run.line_top && ly < run.line_top + run.line_height {
                        for g in run.glyphs {
                            let idx = g.metadata >> 32;
                            if lx >= g.x && lx <= g.x + g.w && idx > 0 {
                                return layout.inline_nodes.get(idx - 1).cloned();
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    layout
        .regions
        .iter()
        .find(|r| {
            let py = if r.fixed { pv } else { py };
            px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h
        })
        .map(|r| r.node.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Fetched;

    fn build(html: &str, width: f32) -> Layout {
        let mut fs = FontSystem::new();
        let f = Fetched::simple("about:blank", html.into());
        crate::page::build(&mut fs, &f, width, 800.0, 1.0)
    }

    #[test]
    fn paragraphs_stack_and_collapse_margins() {
        let l = build("<body style='margin:0'><p>one</p><p>two</p></body>", 600.0);
        let ys: Vec<f32> = l.items.iter().filter_map(|i| if let Item::Text(t) = i { Some(t.y) } else { None }).collect();
        assert_eq!(ys.len(), 2);
        // الهوامش 16px بين الفقرتين تنهار إلى 16 لا 32
        let line_h = 16.0 * 1.35;
        assert!((ys[1] - ys[0] - (line_h + 16.0)).abs() < 1.5, "gap = {}", ys[1] - ys[0]);
    }

    #[test]
    fn wrapping_increases_height() {
        let narrow = build("<body><p>aaa bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm</p></body>", 120.0);
        let wide = build("<body><p>aaa bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm</p></body>", 900.0);
        assert!(narrow.height > wide.height + 20.0);
    }

    #[test]
    fn display_none_and_hidden_are_skipped() {
        let l = build("<body><p style='display:none'>x</p><div hidden>y</div><script>z</script></body>", 400.0);
        assert!(l.items.is_empty());
    }

    #[test]
    fn link_hit_test_with_absolute_base() {
        let mut fs = FontSystem::new();
        let f = Fetched::simple("https://a.test/dir/", "<body style='margin:0'><a href='go'>click me</a></body>".into());
        let l = crate::page::build(&mut fs, &f, 400.0, 800.0, 1.0);
        assert_eq!(l.links, vec!["https://a.test/dir/go".to_string()]);
        let idx = link_at(&l, 10.0, 8.0, 8.0);
        assert_eq!(idx, Some(0));
        assert_eq!(link_at(&l, 300.0, 8.0, 8.0), None);
    }

    #[test]
    fn flex_row_places_items_side_by_side_and_rtl_mirrors() {
        let html = "<body style='margin:0'><div style='display:flex'><div style='width:100px'>a</div><div style='width:100px'>b</div></div></body>";
        let l = build(html, 600.0);
        let xs: Vec<f32> = l.items.iter().filter_map(|i| if let Item::Text(t) = i { Some(t.x) } else { None }).collect();
        assert_eq!(xs.len(), 2);
        assert!((xs[1] - xs[0] - 100.0).abs() < 1.0);
        let r = build(&html.replace("<body", "<body dir='rtl'"), 600.0);
        let xs: Vec<f32> = r.items.iter().filter_map(|i| if let Item::Text(t) = i { Some(t.x) } else { None }).collect();
        assert!(xs[0] > xs[1], "في RTL يظهر العنصر الأول على اليمين");
    }

    fn texts(l: &Layout) -> Vec<(f32, f32, String)> {
        l.items
            .iter()
            .filter_map(|i| if let Item::Text(t) = i { Some((t.x, t.y, t.buf.lines.iter().map(|ln| ln.text().to_string()).collect::<Vec<_>>().join("\n"))) } else { None })
            .collect()
    }

    #[test]
    fn floats_sit_side_by_side_and_clear_works() {
        let l = build("<body style='margin:0'><div style='width:400px'><div style='float:left;width:100px;height:50px'>a</div>\
            <div style='float:left;width:100px;height:50px'>b</div><div style='clear:both'>c</div></div></body>", 600.0);
        let t = texts(&l);
        assert_eq!(t.len(), 3);
        assert!((t[1].0 - t[0].0 - 100.0).abs() < 1.0, "x: {} {}", t[0].0, t[1].0);
        assert!(t[2].1 >= 50.0 - 1.0, "clear يجب أن ينزل تحت العائمين: y={}", t[2].1);
    }

    #[test]
    fn text_wraps_around_float() {
        let l = build("<body style='margin:0'><div style='width:300px'><div style='float:left;width:100px;height:100px'>F</div>\
            <p style='margin:0'>one two three four five six seven eight nine ten eleven twelve</p></div></body>", 600.0);
        let t = texts(&l);
        let para = t.iter().find(|x| x.2.contains("one")).unwrap();
        assert!(para.0 >= 99.0, "النص يبدأ بعد العائم: x={}", para.0);
    }

    #[test]
    fn absolute_uses_positioned_ancestor() {
        let l = build("<body style='margin:0'><div style='position:relative;margin-left:50px;height:40px'><div style='position:absolute;left:10px;top:5px'>x</div></div></body>", 600.0);
        let t = texts(&l);
        assert_eq!(t.len(), 1);
        assert!((t[0].0 - 60.0).abs() < 1.0 && (t[0].1 - 5.0).abs() < 1.0, "pos = {} {}", t[0].0, t[0].1);
    }

    #[test]
    fn pseudo_elements_generate_content() {
        let l = build("<head><style>p::before{content:'AB-'} p::after{content:attr(data-x)}</style></head><body><p data-x='Z'>mid</p></body>", 600.0);
        let t = texts(&l);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].2, "AB-midZ");
    }

    #[test]
    fn inline_block_stays_inside_the_text_line() {
        let l = build("<body style='margin:0'><p style='margin:0'>before <span style='display:inline-block;width:40px;height:10px;background:#f00'></span> after</p></body>", 600.0);
        let boxes = l.items.iter().filter(|i| matches!(i, Item::Box(_))).count();
        let t = texts(&l);
        assert_eq!(boxes, 1);
        assert_eq!(t.len(), 1, "نص واحد في سطر واحد: {:?}", t);
        assert!(t[0].2.starts_with("before") && t[0].2.ends_with("after"));
    }

    #[test]
    fn nth_child_selector_applies() {
        let l = build("<head><style>li:nth-child(2){display:none}</style></head><body><ul><li>a</li><li>b</li><li>c</li></ul></body>", 600.0);
        let all: String = texts(&l).iter().map(|x| x.2.clone()).collect::<Vec<_>>().join(",");
        assert!(all.contains('a') && all.contains('c') && !all.contains('b'), "{all}");
    }

    #[test]
    fn controls_render_value_and_placeholder() {
        let l = build("<body><input value='hello'><input placeholder='ph'><button>Go</button></body>", 600.0);
        let all: String = texts(&l).iter().map(|x| x.2.clone()).collect::<Vec<_>>().join("|");
        assert!(all.contains("hello") && all.contains("ph") && all.contains("Go"), "{all}");
        assert_eq!(l.controls.len(), 2);
    }

    #[test]
    fn anchors_are_recorded() {
        let l = build("<body><p>x</p><div id='target'>y</div></body>", 400.0);
        assert!(l.anchors.get("target").copied().unwrap_or(0.0) > 10.0);
    }
}

