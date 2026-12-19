//! محرك التخطيط: يحوّل DOM + الأنماط إلى قائمة عناصر قابلة للرسم.
//! يدعم: block flow، الهوامش المنهارة، inline مع التفاف النص (Unicode/BiDi عبر cosmic-text)،
//! القوائم، الجداول، flexbox (صف) وgrid (أعمدة)، والاتجاه RTL.

use crate::css::{Color, Len};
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

pub struct BoxItem {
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

pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub node: Node,
}

pub struct Layout {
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
    size: f32,
    line_height: f32,
    underline: bool,
    strike: bool,
    link: Option<usize>,
    inl: Option<usize>,
}

fn span_attr(st: &Style, link: Option<usize>, inl: Option<usize>) -> SpanAttr {
    SpanAttr {
        color: if st.invisible { Color::TRANSPARENT } else { st.color },
        weight: st.weight,
        italic: st.italic,
        family: st.family,
        size: st.font_size,
        line_height: st.line_height,
        underline: st.underline,
        strike: st.strike,
        link,
        inl,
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
        self.text.chars().any(|c| !c.is_whitespace())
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
}

struct ImgPiece {
    node: Node,
    img: Arc<DecodedImage>,
    w: f32,
    h: f32,
    link: Option<usize>,
    radius: f32,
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
    images: &'a HashMap<String, Arc<DecodedImage>>,
    img_cache: HashMap<(usize, u32, u32), Rc<Vec<u32>>>,
}

impl<'a> Ctx<'a> {
    fn img_for(&self, node: &Node) -> Option<Arc<DecodedImage>> {
        let src = dom::image_src(node)?;
        let key = crate::net::image_key(&self.base, &src)?;
        self.images.get(&key).cloned()
    }

    fn image_size(&self, node: &Node, st: &Style, img: &DecodedImage, avail: f32) -> (f32, f32) {
        let s = self.scale;
        let iw = img.w as f32 * s;
        let ih = img.h as f32 * s;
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

    fn scaled_pixels(&mut self, img: &Arc<DecodedImage>, dw: u32, dh: u32) -> Rc<Vec<u32>> {
        let key = (Arc::as_ptr(img) as usize, dw, dh);
        if let Some(v) = self.img_cache.get(&key) {
            return v.clone();
        }
        let mut out = Vec::with_capacity((dw * dh) as usize);
        let resized = if dw == img.w && dh == img.h {
            None
        } else {
            image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(img.w, img.h, &img.rgba[..])
                .map(|buf| image::imageops::resize(&buf, dw, dh, image::imageops::FilterType::Triangle))
        };
        let data: &[u8] = match &resized {
            Some(r) => r.as_raw().as_slice(),
            None => &img.rgba[..],
        };
        if data.len() == (dw * dh * 4) as usize {
            for c in data.chunks_exact(4) {
                out.push(((c[3] as u32) << 24) | ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32);
            }
        }
        let rc = Rc::new(out);
        self.img_cache.insert(key, rc.clone());
        rc
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_image(&mut self, img: &Arc<DecodedImage>, x: f32, y: f32, w: f32, h: f32, radius: f32, link: Option<usize>, node: Option<Node>) {
        let dw = w.round().max(1.0) as u32;
        let dh = h.round().max(1.0) as u32;
        let px = self.scaled_pixels(img, dw, dh);
        self.items.push(Item::Image(ImageItem { x, y, w: dw as f32, h: dh as f32, px, link, radius, node }));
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

    fn flatten(&mut self, parent: &Node, pst: &Rc<Style>, link: Option<usize>, inl: Option<usize>, out: &mut Vec<Piece>) {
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
                    if tag == "img" {
                        if let Some(img) = self.img_for(&child) {
                            out.push(Piece::Image { node: child.clone(), st: st.clone(), link, img });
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
                    if tag == "input" {
                        let ty = dom::attr(&child, "type").unwrap_or_default().to_ascii_lowercase();
                        let val = dom::attr(&child, "value").unwrap_or_default();
                        let ph = dom::attr(&child, "placeholder").unwrap_or_default();
                        let mut g = (*st).clone();
                        let text = match ty.as_str() {
                            "submit" | "button" | "reset" => format!("[ {} ]", if val.is_empty() { "OK".into() } else { val }),
                            "checkbox" => "☐".to_string(),
                            "radio" => "◯".to_string(),
                            "image" => "[ ]".to_string(),
                            _ => {
                                g.color = Color::rgb(0x77, 0x77, 0x77);
                                let inner = if !val.is_empty() { val } else if !ph.is_empty() { ph } else { "          ".into() };
                                format!("[ {inner} ]")
                            }
                        };
                        let idx = self.inline_nodes.len();
                        self.inline_nodes.push(child.clone());
                        out.push(Piece::Text { text, st: Rc::new(g), link, inl: Some(idx) });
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
                    let is_button = tag == "button";
                    let idx = self.inline_nodes.len();
                    self.inline_nodes.push(child.clone());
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
                .family(cfam(sa.family))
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
            if (sa.size - st.font_size).abs() > 0.01 || (sa.line_height - st.line_height).abs() > 0.01 {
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

    fn emit_run(&mut self, run: &mut Run, st: &Style, x: f32, y: f32, w: f32) -> f32 {
        run.finish();
        if !run.visible() {
            return 0.0;
        }
        let buf = self.make_buffer(run, st, Some(w.max(1.0)));
        let (_, h) = Self::buffer_size(&buf);
        self.items.push(Item::Text(TextItem { x, y, w, h, buf, color: st.color }));
        h
    }

    fn measure_run(&mut self, run: &mut Run, st: &Style) -> f32 {
        run.finish();
        if !run.visible() {
            return 0.0;
        }
        let buf = self.make_buffer(run, st, None);
        Self::buffer_size(&buf).0
    }

    // ───── التدفق العمودي ─────

    fn layout_flow(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32, w: f32, link: Option<usize>) -> (f32, f32) {
        let mut pieces = Vec::new();
        self.flatten(node, st, link, None, &mut pieces);
        let mut run = Run::new();
        let mut row: Vec<ImgPiece> = Vec::new();
        let mut cursor = 0.0f32;
        let mut pending = 0.0f32;
        for p in pieces {
            match p {
                Piece::Text { text, st: ps, link: l, inl } => {
                    if !row.is_empty() {
                        if text.trim().is_empty() {
                            continue;
                        }
                        self.flush_images(&mut row, st, x, y, w, &mut cursor, &mut pending);
                    }
                    run.push_text(&text, &ps, l, inl)
                }
                Piece::Break => {
                    if !row.is_empty() {
                        self.flush_images(&mut row, st, x, y, w, &mut cursor, &mut pending);
                    }
                    run.push_break(st)
                }
                Piece::Image { node: n, st: ist, link: l, img } => {
                    if run.visible() {
                        self.flush(&mut run, st, x, y, w, &mut cursor, &mut pending);
                    }
                    let (iw, ih) = self.image_size(&n, &ist, &img, w);
                    row.push(ImgPiece { node: n.clone(), img, w: iw, h: ih, link: l, radius: ist.radius * self.scale });
                }
                Piece::Block { node: n, st: bst, link: l } => {
                    self.flush(&mut run, st, x, y, w, &mut cursor, &mut pending);
                    self.flush_images(&mut row, st, x, y, w, &mut cursor, &mut pending);
                    let (mt, _, _, _) = self.margins(&bst, w);
                    let gap = collapse(pending, mt);
                    let top = y + cursor + gap;
                    let out = self.layout_block(&n, &bst, x, top, w, l, None);
                    cursor += gap + out.h;
                    pending = out.mb;
                }
            }
        }
        self.flush(&mut run, st, x, y, w, &mut cursor, &mut pending);
        self.flush_images(&mut row, st, x, y, w, &mut cursor, &mut pending);
        (cursor, pending)
    }

    #[allow(clippy::too_many_arguments)]
    fn flush_images(&mut self, row: &mut Vec<ImgPiece>, st: &Rc<Style>, x: f32, y: f32, w: f32, cursor: &mut f32, pending: &mut f32) {
        if row.is_empty() {
            return;
        }
        let gap = 4.0 * self.scale;
        let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
        let mut used = 0.0f32;
        for (i, p) in row.iter().enumerate() {
            let first = lines.last().unwrap().is_empty();
            if !first && used + gap + p.w > w + 0.5 {
                lines.push(Vec::new());
                used = 0.0;
            }
            let first = lines.last().unwrap().is_empty();
            used += p.w + if first { 0.0 } else { gap };
            lines.last_mut().unwrap().push(i);
        }
        let mut ly = y + *cursor + *pending;
        for mut line in lines {
            let lw: f32 = line.iter().map(|&i| row[i].w).sum::<f32>() + gap * (line.len() as f32 - 1.0);
            let lh = line.iter().map(|&i| row[i].h).fold(0.0, f32::max);
            let start = match (st.align, st.rtl) {
                (Align::Center, _) => x + (w - lw) / 2.0,
                (Align::Right, _) | (Align::Auto, true) => x + w - lw,
                _ => x,
            };
            if st.rtl {
                line.reverse();
            }
            let mut cx = start;
            for i in line {
                let p = &row[i];
                let (img, pw, ph, l, r, nd) = (p.img.clone(), p.w, p.h, p.link, p.radius, p.node.clone());
                self.emit_image(&img, cx, ly + (lh - ph) / 2.0, pw, ph, r, l, Some(nd));
                cx += pw + gap;
            }
            ly += lh;
        }
        *cursor = ly - y;
        *pending = 0.0;
        row.clear();
    }

    #[allow(clippy::too_many_arguments)]
    fn flush(&mut self, run: &mut Run, st: &Rc<Style>, x: f32, y: f32, w: f32, cursor: &mut f32, pending: &mut f32) {
        if run.visible() {
            let top = y + *cursor + *pending;
            let h = self.emit_run(run, st, x, top, w);
            *cursor += *pending + h;
            *pending = 0.0;
        }
        *run = Run::new();
    }

    // ───── الصناديق ─────

    #[allow(clippy::too_many_arguments)]
    fn layout_block(&mut self, node: &Node, st: &Rc<Style>, x: f32, y: f32, cw: f32, link: Option<usize>, forced_w: Option<f32>) -> BlockOut {
        if dom::tag(node) == Some("img") {
            if let Some(img) = self.img_for(node) {
                let (_, mr, mb, ml) = self.margins(st, cw);
                let avail = forced_w.map(|f| f).unwrap_or((cw - ml - mr).max(1.0));
                let (iw, ih) = self.image_size(node, st, &img, avail);
                let mut bx = x + ml;
                if st.margin_auto[3] && st.margin_auto[1] && cw > iw {
                    bx = x + (cw - iw) / 2.0;
                }
                self.emit_image(&img, bx, y, iw, ih, st.radius * self.scale, link, Some(node.clone()));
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

        let needs_box = (st.bg.a > 0 && !st.invisible) || bw.iter().any(|b| *b > 0.0);
        let box_idx = if needs_box {
            self.items.push(Item::Box(BoxItem { x: bx, y, w: total_w, h: 0.0, bg: Color::TRANSPARENT, borders: [(0.0, Color::BLACK); 4], radius: 0.0 }));
            Some(self.items.len() - 1)
        } else {
            None
        };

        let (mut h_content, trailing) = match st.display {
            Display::Flex => (self.layout_flex(node, st, cx, cy, content_w, link), 0.0),
            Display::Grid => (self.layout_grid(node, st, cx, cy, content_w, link), 0.0),
            Display::Table => (self.layout_table(node, st, cx, cy, content_w, link), 0.0),
            _ => self.layout_flow(node, st, cx, cy, content_w, link),
        };

        if st.display == Display::ListItem && st.list != ListType::None {
            self.emit_marker(node, st, cx, cy, content_w);
        }

        let explicit_h = st.height.as_ref().filter(|l| l.pct == 0.0).map(|l| {
            let v = self.px(l, st, 0.0);
            if st.border_box { (v - extra_top - extra_bot).max(0.0) } else { v.max(0.0) }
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
        let h = extra_top + h_content + extra_bot;

        if let Some(i) = box_idx {
            if let Item::Box(b) = &mut self.items[i] {
                b.h = h;
                if !st.invisible {
                    b.bg = st.bg;
                    for k in 0..4 {
                        b.borders[k] = (bw[k], st.border_c[k]);
                    }
                }
                b.radius = st.radius * self.scale;
            }
        }
        self.regions.push(Region { x: bx, y, w: total_w, h, node: node.clone() });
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
        self.items.push(Item::Text(TextItem { x: mx, y: cy, w: mw, h: mh, buf, color: st.color }));
    }

    // ───── القياس (max-content) ─────

    fn max_content(&mut self, node: &Node, st: &Rc<Style>) -> f32 {
        if dom::tag(node) == Some("img") {
            if let Some(img) = self.img_for(node) {
                return self.image_size(node, st, &img, 1.0e6).0;
            }
        }
        let pad = self.pads(st, 0.0);
        let bw = self.borders(st);
        let extra = pad[1] + pad[3] + bw[1] + bw[3];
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
        let mut run = Run::new();
        for p in pieces {
            match p {
                Piece::Text { text, st: ps, link, inl } => run.push_text(&text, &ps, link, inl),
                Piece::Break => {
                    best = best.max(self.measure_run(&mut run, st));
                    run = Run::new();
                }
                Piece::Image { node: n, st: ist, img, .. } => {
                    let w = self.image_size(&n, &ist, &img, 1.0e6).0;
                    best = best.max(w);
                }
                Piece::Block { node: n, st: bst, .. } => {
                    best = best.max(self.measure_run(&mut run, st));
                    run = Run::new();
                    let (_, mr, _, ml) = self.margins(&bst, 0.0);
                    best = best.max(self.max_content(&n, &bst) + ml + mr);
                }
            }
        }
        best.max(self.measure_run(&mut run, st))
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
                    if cs.display != Display::None {
                        out.push(Child::Node(child.clone(), cs));
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn shift_range(&mut self, from: usize, to: usize, dx: f32, dy: f32) {
        for it in &mut self.items[from..to] {
            match it {
                Item::Box(b) => {
                    b.x += dx;
                    b.y += dy;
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
    }

    /// يضع مجموعة عناصر في سطر واحد بإحداثيات أفقية محددة ويرجع ارتفاع السطر.
    #[allow(clippy::too_many_arguments)]
    fn place_line(&mut self, kids: &[&Child], xs: &[f32], ws: &[f32], y: f32, align: AlignItems, mirror: Option<(f32, f32)>, link: Option<usize>) -> f32 {
        struct Rec {
            from: usize,
            to: usize,
            outer: f32,
            mt: f32,
            mb: f32,
            box_idx: Option<usize>,
            stretch: bool,
        }
        let mut recs: Vec<Rec> = Vec::new();
        for (i, kid) in kids.iter().enumerate() {
            let from = self.items.len();
            match kid {
                Child::Node(n, cs) => {
                    let (mt, mr, mb, ml) = self.margins(cs, ws[i]);
                    let out = self.layout_block(n, cs, xs[i], y + mt, ws[i], link, Some((ws[i] - ml - mr).max(0.0)));
                    recs.push(Rec { from, to: self.items.len(), outer: mt + out.h + mb, mt, mb, box_idx: out.box_idx, stretch: cs.height.is_none() });
                }
                Child::Text(t, cs) => {
                    let mut run = Run::new();
                    run.push_text(t, cs, None, None);
                    let h = self.emit_run(&mut run, cs, xs[i], y, ws[i]);
                    recs.push(Rec { from, to: self.items.len(), outer: h, mt: 0.0, mb: 0.0, box_idx: None, stretch: false });
                }
            }
        }
        let line_h = recs.iter().map(|r| r.outer).fold(0.0, f32::max);
        for r in &recs {
            let dy = match align {
                AlignItems::Center => (line_h - r.outer) / 2.0,
                AlignItems::End => line_h - r.outer,
                _ => 0.0,
            };
            if dy != 0.0 {
                self.shift_range(r.from, r.to, 0.0, dy);
            }
            if align == AlignItems::Stretch && r.stretch {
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
                    self.shift_range(r.from, r.to, dx, 0.0);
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
                    base.push(b.max(0.0));
                    grow.push(cs.grow);
                    shrink.push(cs.shrink);
                }
                Child::Text(..) => {
                    base.push(self.child_outer_max(k));
                    grow.push(0.0);
                    shrink.push(1.0);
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
                let total_shrink: f32 = line.iter().map(|&i| shrink[i] * base[i]).sum();
                if total_shrink > 0.0 {
                    for (j, &i) in line.iter().enumerate() {
                        widths[j] = (widths[j] + free * shrink[i] * base[i] / total_shrink).max(0.0);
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
            let mut xs = Vec::new();
            let mut cur = x + offset;
            for (j, _) in line.iter().enumerate() {
                xs.push(cur);
                cur += widths[j] + gap_c + spacing;
            }
            let refs: Vec<&Child> = line.iter().map(|&i| &kids[i]).collect();
            let lh = self.place_line(&refs, &xs, &widths, y + cursor_y, st.align_items, if st.rtl { Some((x, w)) } else { None }, link);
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
            let lh = self.place_line(&row, &xs, &ws, y + cursor_y, st.align_items, if st.rtl { Some((x, w)) } else { None }, link);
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
        for r in &rows {
            let mut kids = Vec::new();
            let mut xs = Vec::new();
            let mut ws = Vec::new();
            let mut col = 0;
            let mut cur = x;
            for (n, cs, span) in r {
                let cw: f32 = widths[col..(col + span).min(ncols)].iter().sum();
                kids.push(Child::Node(n.clone(), cs.clone()));
                xs.push(cur);
                ws.push(cw);
                cur += cw;
                col += span;
            }
            let refs: Vec<&Child> = kids.iter().collect();
            let lh = self.place_line(&refs, &xs, &ws, y + cursor, AlignItems::Stretch, if st.rtl { Some((x, w)) } else { None }, link);
            cursor += lh;
        }
        cursor
    }
}

fn cfam(f: Family) -> CFamily<'static> {
    match f {
        Family::Sans => CFamily::SansSerif,
        Family::Serif => CFamily::Serif,
        Family::Mono => CFamily::Monospace,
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
        images,
        img_cache: HashMap::new(),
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
    }
    Layout { regions: ctx.regions, inline_nodes: ctx.inline_nodes, items: ctx.items, height, canvas_bg, links: ctx.links, title, anchors: ctx.anchors }
}

/// عنصر الرابط عند نقطة (إحداثيات المستند). يرجع رقم الرابط.
pub fn link_at(layout: &Layout, px: f32, py: f32) -> Option<usize> {
    for it in layout.items.iter().rev() {
        if let Item::Image(i) = it {
            if i.link.is_some() && px >= i.x && px <= i.x + i.w && py >= i.y && py <= i.y + i.h {
                return i.link;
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
        let idx = link_at(&l, 10.0, 8.0);
        assert_eq!(idx, Some(0));
        assert_eq!(link_at(&l, 300.0, 8.0), None);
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

    #[test]
    fn anchors_are_recorded() {
        let l = build("<body><p>x</p><div id='target'>y</div></body>", 400.0);
        assert!(l.anchors.get("target").copied().unwrap_or(0.0) > 10.0);
    }
}

/// العقدة تحت النقطة (إحداثيات المستند): صورة، ثم عنصر inline، ثم أعمق صندوق.
pub fn hit_node(layout: &Layout, px: f32, py: f32) -> Option<Node> {
    for it in layout.items.iter().rev() {
        match it {
            Item::Image(i) if px >= i.x && px <= i.x + i.w && py >= i.y && py <= i.y + i.h => {
                if let Some(n) = &i.node {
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
    layout.regions.iter().find(|r| px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h).map(|r| r.node.clone())
}
