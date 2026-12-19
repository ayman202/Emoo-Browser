//! حساب الأنماط (cascade + inheritance) لكل عنصر.

use crate::css::*;
use crate::dom::{self, Node};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Display {
    None,
    Inline,
    Block,
    ListItem,
    Flex,
    Grid,
    Table,
    TableRow,
    TableCell,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Auto,
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Family {
    Sans,
    Serif,
    Mono,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ListType {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    LowerAlpha,
    UpperAlpha,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Transform {
    None,
    Upper,
    Lower,
    Capital,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Justify {
    Start,
    End,
    Center,
    Between,
    Around,
    Evenly,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AlignItems {
    Stretch,
    Start,
    End,
    Center,
}

#[derive(Clone, Debug)]
pub enum Track {
    Fr(f32),
    Len(Len),
}

#[derive(Clone, Debug)]
pub struct Style {
    pub display: Display,
    pub color: Color,
    pub bg: Color,
    pub font_size: f32,
    pub weight: u16,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub family: Family,
    pub align: Align,
    pub rtl: bool,
    pub line_height: f32,
    pub pre: bool,
    pub nowrap: bool,
    pub transform: Transform,
    pub list: ListType,
    pub invisible: bool,
    pub vars: Rc<HashMap<String, String>>,
    // الصندوق (غير موروثة)
    pub margin: [Len; 4], // أعلى، يمين، أسفل، يسار
    pub margin_auto: [bool; 4],
    pub padding: [Len; 4],
    pub border_w: [f32; 4],
    pub border_c: [Color; 4],
    pub radius: f32,
    pub width: Option<Len>,
    pub min_width: Option<Len>,
    pub max_width: Option<Len>,
    pub height: Option<Len>,
    pub min_height: Option<Len>,
    pub border_box: bool,
    // flex / grid
    pub flex_col: bool,
    pub flex_reverse: bool,
    pub wrap: bool,
    pub justify: Justify,
    pub align_items: AlignItems,
    pub grow: f32,
    pub shrink: f32,
    pub basis: Option<Len>,
    pub gap_row: Len,
    pub gap_col: Len,
    pub grid_cols: Vec<Track>,
    pub grid_auto_min: Option<Len>, // repeat(auto-fit/fill, minmax(X, 1fr))
}

impl Default for Style {
    fn default() -> Style {
        Style {
            display: Display::Inline,
            color: Color::BLACK,
            bg: Color::TRANSPARENT,
            font_size: 16.0,
            weight: 400,
            italic: false,
            underline: false,
            strike: false,
            family: Family::Sans,
            align: Align::Auto,
            rtl: false,
            line_height: 1.35,
            pre: false,
            nowrap: false,
            transform: Transform::None,
            list: ListType::Disc,
            invisible: false,
            vars: Rc::new(HashMap::new()),
            margin: [Len::default(); 4],
            margin_auto: [false; 4],
            padding: [Len::default(); 4],
            border_w: [0.0; 4],
            border_c: [Color::BLACK; 4],
            radius: 0.0,
            width: None,
            min_width: None,
            max_width: None,
            height: None,
            min_height: None,
            border_box: false,
            flex_col: false,
            flex_reverse: false,
            wrap: false,
            justify: Justify::Start,
            align_items: AlignItems::Stretch,
            grow: 0.0,
            shrink: 1.0,
            basis: None,
            gap_row: Len::default(),
            gap_col: Len::default(),
            grid_cols: Vec::new(),
            grid_auto_min: None,
        }
    }
}

impl Style {
    pub fn inherit(&self) -> Style {
        Style {
            color: self.color,
            font_size: self.font_size,
            weight: self.weight,
            italic: self.italic,
            underline: self.underline,
            strike: self.strike,
            family: self.family,
            align: self.align,
            rtl: self.rtl,
            line_height: self.line_height,
            pre: self.pre,
            nowrap: self.nowrap,
            transform: self.transform,
            list: self.list,
            invisible: self.invisible,
            vars: self.vars.clone(),
            ..Style::default()
        }
    }

    pub fn is_block_level(&self) -> bool {
        !matches!(self.display, Display::Inline | Display::None)
    }
}

const UA_CSS: &str = include_str!("ua.css");

pub struct Cascade {
    index: RuleIndex,
    pub vw: f32,
    pub vh: f32,
}

impl Cascade {
    pub fn new(author_sheets: &[String], vw: f32, vh: f32) -> Cascade {
        let mut rules = Vec::new();
        let mut order = 0;
        parse_stylesheet(UA_CSS, false, vw, vh, &mut order, &mut rules);
        for s in author_sheets {
            parse_stylesheet(s, true, vw, vh, &mut order, &mut rules);
        }
        Cascade { index: RuleIndex::build(rules), vw, vh }
    }

    pub fn compute(&self, el: &Node, parent: &Style) -> Style {
        let mut st = parent.inherit();
        match dom::attr(el, "dir").map(|d| d.to_ascii_lowercase()).as_deref() {
            Some("rtl") => st.rtl = true,
            Some("ltr") => st.rtl = false,
            _ => {}
        }

        // (أولوية، تخصيص، ترتيب، قاعدة)
        let mut all: Vec<((u8, (u32, u32, u32), usize), Decl)> = Vec::new();
        let mut hints = Vec::new();
        if let Some(a) = dom::attr(el, "align") {
            hints.push(Decl { name: "text-align".into(), value: a, important: false });
        }
        if let Some(c) = dom::attr(el, "bgcolor") {
            hints.push(Decl { name: "background-color".into(), value: c, important: false });
        }
        if dom::tag(el) == Some("font") {
            if let Some(c) = dom::attr(el, "color") {
                hints.push(Decl { name: "color".into(), value: c, important: false });
            }
        }
        if dom::tag(el) == Some("table") {
            if let Some(b) = dom::attr(el, "border") {
                if b.trim().parse::<f32>().map_or(false, |v| v > 0.0) {
                    hints.push(Decl { name: "border".into(), value: "1px solid #999".into(), important: false });
                }
            }
        }
        if matches!(dom::tag(el), Some("td") | Some("th")) {
            if let Some(w) = dom::attr(el, "width") {
                let w = w.trim().to_string();
                let v = if w.ends_with('%') { w } else { format!("{}px", w.trim_end_matches("px")) };
                hints.push(Decl { name: "width".into(), value: v, important: false });
            }
        }
        for h in hints {
            all.push(((1, (0, 0, 0), 0), h));
        }
        for r in self.index.matching(el) {
            for d in r.decls.iter() {
                let prio = if d.important { 2 } else if r.author { 1 } else { 0 };
                all.push(((prio, r.spec, r.order), d.clone()));
            }
        }
        if let Some(inline) = dom::attr(el, "style") {
            for d in parse_decls(&inline) {
                let prio = if d.important { 2 } else { 1 };
                all.push(((prio, (1000, 0, 0), usize::MAX), d));
            }
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));

        // الخصائص المخصصة أولًا
        for (_, d) in &all {
            if d.name.starts_with("--") {
                let mut m = (*st.vars).clone();
                m.insert(d.name.clone(), d.value.clone());
                st.vars = Rc::new(m);
            }
        }
        let parent_font = parent.font_size;
        for (_, d) in &all {
            if d.name.starts_with("--") {
                continue;
            }
            let value = if d.value.contains("var(") {
                match subst_vars(&d.value, &st.vars) {
                    Some(v) => v,
                    None => continue,
                }
            } else {
                d.value.clone()
            };
            self.apply(&mut st, &d.name, value.trim(), parent_font);
        }
        st
    }

    fn lctx(&self, font: f32, base: f32) -> LenCtx {
        LenCtx { font, pct_base: base, vw: self.vw, vh: self.vh }
    }

    fn color_of(&self, st: &Style, v: &str) -> Option<Color> {
        if v.eq_ignore_ascii_case("currentcolor") {
            return Some(st.color);
        }
        parse_color(v)
    }

    fn apply(&self, st: &mut Style, name: &str, v: &str, parent_font: f32) {
        let lower = v.to_ascii_lowercase();
        if matches!(lower.as_str(), "inherit" | "initial" | "unset" | "revert") {
            return;
        }
        match name {
            "display" => {
                st.display = match lower.as_str() {
                    "none" => Display::None,
                    "block" | "flow-root" | "contents" => Display::Block,
                    "inline" | "inline-block" | "ruby" => Display::Inline,
                    "list-item" => Display::ListItem,
                    "flex" | "inline-flex" => Display::Flex,
                    "grid" | "inline-grid" => Display::Grid,
                    "table" | "inline-table" => Display::Table,
                    "table-row" => Display::TableRow,
                    "table-cell" => Display::TableCell,
                    "table-row-group" | "table-header-group" | "table-footer-group" | "table-caption" => Display::Block,
                    _ => st.display,
                }
            }
            "color" => {
                if let Some(c) = self.color_of(st, v) {
                    st.color = c;
                }
            }
            "background-color" => {
                if let Some(c) = self.color_of(st, v) {
                    st.bg = c;
                }
            }
            "background" => {
                if let Some(c) = first_color_in(v) {
                    st.bg = c;
                } else if lower == "none" || lower.starts_with("url(") || lower == "transparent" {
                    st.bg = Color::TRANSPARENT;
                }
            }
            "background-image" => {
                if lower.contains("gradient") {
                    if let Some(c) = first_color_in(v) {
                        st.bg = c;
                    }
                }
            }
            "font-size" => {
                let size = match lower.as_str() {
                    "xx-small" => Some(9.0),
                    "x-small" => Some(10.0),
                    "small" => Some(13.0),
                    "medium" => Some(16.0),
                    "large" => Some(18.0),
                    "x-large" => Some(24.0),
                    "xx-large" => Some(32.0),
                    "smaller" => Some(parent_font * 0.83),
                    "larger" => Some(parent_font * 1.2),
                    _ => parse_len(v).map(|l| l.resolve(&self.lctx(parent_font, parent_font))),
                };
                if let Some(s) = size {
                    st.font_size = s.clamp(1.0, 400.0);
                }
            }
            "font-weight" => {
                st.weight = match lower.as_str() {
                    "normal" => 400,
                    "bold" => 700,
                    "bolder" => 700,
                    "lighter" => 300,
                    n => n.parse::<u16>().unwrap_or(st.weight).clamp(100, 900),
                }
            }
            "font-style" => st.italic = lower == "italic" || lower == "oblique",
            "font-family" => st.family = family_of(&lower).unwrap_or(st.family),
            "font" => self.apply_font_shorthand(st, v, parent_font),
            "text-align" => {
                st.align = match lower.as_str() {
                    "left" => Align::Left,
                    "right" => Align::Right,
                    "center" | "-webkit-center" => Align::Center,
                    "justify" => Align::Justify,
                    "start" => if st.rtl { Align::Right } else { Align::Left },
                    "end" => if st.rtl { Align::Left } else { Align::Right },
                    _ => st.align,
                }
            }
            "text-decoration" | "text-decoration-line" => {
                st.underline = lower.contains("underline");
                st.strike = lower.contains("line-through");
            }
            "white-space" => {
                st.pre = matches!(lower.as_str(), "pre" | "pre-wrap" | "pre-line" | "break-spaces");
                st.nowrap = matches!(lower.as_str(), "nowrap" | "pre");
            }
            "text-transform" => {
                st.transform = match lower.as_str() {
                    "uppercase" => Transform::Upper,
                    "lowercase" => Transform::Lower,
                    "capitalize" => Transform::Capital,
                    _ => Transform::None,
                }
            }
            "line-height" => {
                if lower == "normal" {
                    st.line_height = 1.35;
                } else if let Ok(n) = lower.parse::<f32>() {
                    st.line_height = n.clamp(0.5, 5.0);
                } else if let Some(l) = parse_len(v) {
                    let px = l.resolve(&self.lctx(st.font_size, st.font_size));
                    st.line_height = (px / st.font_size).clamp(0.5, 5.0);
                }
            }
            "list-style" | "list-style-type" => {
                st.list = match lower.split_whitespace().next().unwrap_or("") {
                    "none" => ListType::None,
                    "disc" => ListType::Disc,
                    "circle" => ListType::Circle,
                    "square" => ListType::Square,
                    "decimal" | "decimal-leading-zero" | "arabic-indic" => ListType::Decimal,
                    "lower-alpha" | "lower-latin" => ListType::LowerAlpha,
                    "upper-alpha" | "upper-latin" => ListType::UpperAlpha,
                    _ => st.list,
                }
            }
            "direction" => st.rtl = lower == "rtl",
            "visibility" => st.invisible = matches!(lower.as_str(), "hidden" | "collapse"),
            "opacity" => {
                if lower.parse::<f32>().map_or(false, |o| o <= 0.01) {
                    st.invisible = true;
                }
            }
            "margin" => self.box_shorthand(st, v, true),
            "margin-top" => self.set_margin(st, 0, v),
            "margin-right" => self.set_margin(st, 1, v),
            "margin-bottom" => self.set_margin(st, 2, v),
            "margin-left" => self.set_margin(st, 3, v),
            "margin-inline-start" => self.set_margin(st, if st.rtl { 1 } else { 3 }, v),
            "margin-inline-end" => self.set_margin(st, if st.rtl { 3 } else { 1 }, v),
            "margin-block-start" => self.set_margin(st, 0, v),
            "margin-block-end" => self.set_margin(st, 2, v),
            "padding" => self.box_shorthand(st, v, false),
            "padding-top" | "padding-block-start" => self.set_padding(st, 0, v),
            "padding-right" => self.set_padding(st, 1, v),
            "padding-bottom" | "padding-block-end" => self.set_padding(st, 2, v),
            "padding-left" => self.set_padding(st, 3, v),
            "padding-inline-start" => self.set_padding(st, if st.rtl { 1 } else { 3 }, v),
            "padding-inline-end" => self.set_padding(st, if st.rtl { 3 } else { 1 }, v),
            "border" => {
                for i in 0..4 {
                    self.set_border_side(st, i, v);
                }
            }
            "border-top" | "border-block-start" => self.set_border_side(st, 0, v),
            "border-right" => self.set_border_side(st, 1, v),
            "border-bottom" | "border-block-end" => self.set_border_side(st, 2, v),
            "border-left" => self.set_border_side(st, 3, v),
            "border-inline-start" => self.set_border_side(st, if st.rtl { 1 } else { 3 }, v),
            "border-inline-end" => self.set_border_side(st, if st.rtl { 3 } else { 1 }, v),
            "border-color" => {
                if let Some(c) = self.color_of(st, v.split_whitespace().next().unwrap_or("")) {
                    st.border_c = [c; 4];
                }
            }
            "border-width" => {
                if let Some(l) = v.split_whitespace().next().and_then(parse_len) {
                    let w = l.resolve(&self.lctx(st.font_size, 0.0));
                    for i in 0..4 {
                        if st.border_w[i] > 0.0 {
                            st.border_w[i] = w;
                        }
                    }
                }
            }
            "border-style" => {
                if lower == "none" || lower == "hidden" {
                    st.border_w = [0.0; 4];
                }
            }
            "border-radius" => {
                if let Some(l) = v.split(['/', ' ']).next().and_then(parse_len) {
                    st.radius = l.resolve(&self.lctx(st.font_size, 0.0)).clamp(0.0, 999.0);
                }
            }
            "width" => st.width = if lower == "auto" { None } else { parse_len(v) },
            "min-width" => st.min_width = parse_len(v),
            "max-width" => st.max_width = if lower == "none" { None } else { parse_len(v) },
            "height" => st.height = if lower == "auto" { None } else { parse_len(v) },
            "min-height" => st.min_height = parse_len(v),
            "box-sizing" => st.border_box = lower == "border-box",
            "flex-direction" => {
                st.flex_col = lower.starts_with("column");
                st.flex_reverse = lower.ends_with("reverse");
            }
            "flex-flow" => {
                st.flex_col = lower.contains("column");
                st.flex_reverse = lower.contains("reverse");
                st.wrap = lower.contains("wrap") && !lower.contains("nowrap");
            }
            "flex-wrap" => st.wrap = lower.starts_with("wrap"),
            "justify-content" => {
                st.justify = match lower.as_str() {
                    "flex-end" | "end" | "right" => Justify::End,
                    "center" => Justify::Center,
                    "space-between" => Justify::Between,
                    "space-around" => Justify::Around,
                    "space-evenly" => Justify::Evenly,
                    _ => Justify::Start,
                }
            }
            "align-items" => {
                st.align_items = match lower.as_str() {
                    "flex-start" | "start" | "baseline" => AlignItems::Start,
                    "flex-end" | "end" => AlignItems::End,
                    "center" => AlignItems::Center,
                    _ => AlignItems::Stretch,
                }
            }
            "flex" => {
                let parts: Vec<&str> = lower.split_whitespace().collect();
                match parts.as_slice() {
                    ["none"] => {
                        st.grow = 0.0;
                        st.shrink = 0.0;
                    }
                    ["auto"] => {
                        st.grow = 1.0;
                        st.shrink = 1.0;
                    }
                    [g] if g.parse::<f32>().is_ok() => {
                        st.grow = g.parse().unwrap_or(0.0);
                        st.shrink = 1.0;
                        st.basis = Some(Len::px(0.0));
                    }
                    [g, rest @ ..] if g.parse::<f32>().is_ok() => {
                        st.grow = g.parse().unwrap_or(0.0);
                        if let Some(s) = rest.first().and_then(|s| s.parse::<f32>().ok()) {
                            st.shrink = s;
                        }
                        if let Some(b) = rest.last().and_then(|b| parse_len(b)) {
                            st.basis = Some(b);
                        }
                    }
                    _ => {}
                }
            }
            "flex-grow" => st.grow = lower.parse().unwrap_or(st.grow),
            "flex-shrink" => st.shrink = lower.parse().unwrap_or(st.shrink),
            "flex-basis" => st.basis = if lower == "auto" { None } else { parse_len(v) },
            "gap" | "grid-gap" => {
                let p: Vec<Len> = v.split_whitespace().filter_map(parse_len).collect();
                if let Some(a) = p.first() {
                    st.gap_row = *a;
                    st.gap_col = *p.get(1).unwrap_or(a);
                }
            }
            "row-gap" | "grid-row-gap" => {
                if let Some(l) = parse_len(v) {
                    st.gap_row = l;
                }
            }
            "column-gap" | "grid-column-gap" => {
                if let Some(l) = parse_len(v) {
                    st.gap_col = l;
                }
            }
            "grid-template-columns" => self.parse_grid_cols(st, v),
            _ => {}
        }
    }

    fn parse_grid_cols(&self, st: &mut Style, v: &str) {
        st.grid_cols.clear();
        st.grid_auto_min = None;
        let lower = v.to_ascii_lowercase();
        let mut toks = split_top(&lower, ' ');
        // توسيع repeat(n, ...)
        let mut expanded = Vec::new();
        for t in toks.drain(..) {
            if let Some(inner) = t.strip_prefix("repeat(").and_then(|r| r.strip_suffix(')')) {
                let args = split_top(inner, ',');
                if args.len() == 2 {
                    let count = args[0].trim();
                    let body = args[1].trim();
                    if count == "auto-fit" || count == "auto-fill" {
                        if let Some(m) = body.strip_prefix("minmax(").and_then(|r| r.strip_suffix(')')) {
                            let a = split_top(m, ',');
                            if let Some(min) = a.first().and_then(|x| parse_len(x.trim())) {
                                st.grid_auto_min = Some(min);
                            }
                        } else if let Some(l) = parse_len(body) {
                            st.grid_auto_min = Some(l);
                        }
                        return;
                    }
                    if let Ok(n) = count.parse::<usize>() {
                        for _ in 0..n.min(24) {
                            expanded.push(body.to_string());
                        }
                        continue;
                    }
                }
                return;
            }
            expanded.push(t);
        }
        for t in expanded {
            let t = t.trim().to_string();
            if let Some(fr) = t.strip_suffix("fr") {
                st.grid_cols.push(Track::Fr(fr.parse().unwrap_or(1.0)));
            } else if let Some(m) = t.strip_prefix("minmax(").and_then(|r| r.strip_suffix(')')) {
                let a = split_top(m, ',');
                if a.get(1).map_or(false, |x| x.trim().ends_with("fr")) {
                    st.grid_cols.push(Track::Fr(a[1].trim().trim_end_matches("fr").parse().unwrap_or(1.0)));
                } else if let Some(l) = a.first().and_then(|x| parse_len(x.trim())) {
                    st.grid_cols.push(Track::Len(l));
                }
            } else if let Some(l) = parse_len(&t) {
                st.grid_cols.push(Track::Len(l));
            } else if t == "auto" || t == "1fr" {
                st.grid_cols.push(Track::Fr(1.0));
            }
        }
    }

    fn apply_font_shorthand(&self, st: &mut Style, v: &str, parent_font: f32) {
        let toks = split_top(v, ' ');
        let mut i = 0;
        while i < toks.len() {
            let t = toks[i].to_ascii_lowercase();
            if t == "italic" || t == "oblique" {
                st.italic = true;
            } else if t == "bold" || t == "bolder" {
                st.weight = 700;
            } else if t == "normal" {
            } else if let Ok(w) = t.parse::<u16>() {
                st.weight = w.clamp(100, 900);
            } else {
                break;
            }
            i += 1;
        }
        if i < toks.len() {
            let (size, lh) = match toks[i].split_once('/') {
                Some((a, b)) => (a.to_string(), Some(b.to_string())),
                None => (toks[i].clone(), None),
            };
            self.apply(st, "font-size", &size, parent_font);
            if let Some(l) = lh {
                self.apply(st, "line-height", &l, parent_font);
            }
            let fam = toks[i + 1..].join(" ").to_ascii_lowercase();
            if let Some(f) = family_of(&fam) {
                st.family = f;
            }
        }
    }

    fn box_shorthand(&self, st: &mut Style, v: &str, margin: bool) {
        let toks = split_top(v, ' ');
        let mut vals: Vec<(Len, bool)> = Vec::new();
        for t in &toks {
            if t.eq_ignore_ascii_case("auto") {
                vals.push((Len::default(), true));
            } else if let Some(l) = parse_len(t) {
                vals.push((l, false));
            } else {
                return;
            }
        }
        if vals.is_empty() || vals.len() > 4 {
            return;
        }
        let g = |i: usize| vals[i % vals.len()];
        let (t, r, b, l) = match vals.len() {
            1 => (g(0), g(0), g(0), g(0)),
            2 => (g(0), g(1), g(0), g(1)),
            3 => (g(0), g(1), g(2), g(1)),
            _ => (g(0), g(1), g(2), g(3)),
        };
        let all = [t, r, b, l];
        for i in 0..4 {
            if margin {
                st.margin[i] = all[i].0;
                st.margin_auto[i] = all[i].1;
            } else if !all[i].1 {
                st.padding[i] = all[i].0;
            }
        }
    }

    fn set_margin(&self, st: &mut Style, i: usize, v: &str) {
        if v.eq_ignore_ascii_case("auto") {
            st.margin_auto[i] = true;
            st.margin[i] = Len::default();
        } else if let Some(l) = parse_len(v) {
            st.margin_auto[i] = false;
            st.margin[i] = l;
        }
    }

    fn set_padding(&self, st: &mut Style, i: usize, v: &str) {
        if let Some(l) = parse_len(v) {
            st.padding[i] = l;
        }
    }

    fn set_border_side(&self, st: &mut Style, i: usize, v: &str) {
        let mut width: Option<f32> = None;
        let mut color: Option<Color> = None;
        let mut none = false;
        for t in split_top(v, ' ') {
            let tl = t.to_ascii_lowercase();
            match tl.as_str() {
                "none" | "hidden" => none = true,
                "thin" => width = Some(1.0),
                "medium" => width = Some(3.0),
                "thick" => width = Some(5.0),
                "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset" => {}
                _ => {
                    if let Some(l) = parse_len(&tl) {
                        width = Some(l.resolve(&self.lctx(st.font_size, 0.0)));
                    } else if let Some(c) = self.color_of(st, &tl) {
                        color = Some(c);
                    }
                }
            }
        }
        if none {
            st.border_w[i] = 0.0;
            return;
        }
        st.border_w[i] = width.unwrap_or(3.0).clamp(0.0, 50.0);
        st.border_c[i] = color.unwrap_or(st.color);
    }
}

fn family_of(lower: &str) -> Option<Family> {
    const MONO: &[&str] = &["monospace", "consolas", "courier", "courier new", "menlo", "monaco", "lucida console", "ui-monospace", "sfmono-regular", "sf mono", "dejavu sans mono", "fira code", "source code pro"];
    const SERIF: &[&str] = &["serif", "georgia", "times", "times new roman", "cambria", "garamond", "palatino", "book antiqua", "ui-serif"];
    const SANS: &[&str] = &["sans-serif", "arial", "helvetica", "helvetica neue", "system-ui", "-apple-system", "blinkmacsystemfont", "segoe ui", "roboto", "inter", "verdana", "tahoma", "trebuchet ms", "open sans", "ui-sans-serif", "cairo", "tajawal", "noto sans", "noto sans arabic", "lato", "poppins"];
    for part in lower.split(',') {
        let p = part.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if MONO.contains(&p) {
            return Some(Family::Mono);
        }
        if SERIF.contains(&p) {
            return Some(Family::Serif);
        }
        if SANS.contains(&p) {
            return Some(Family::Sans);
        }
    }
    None
}

/// استبدال var(--x, fallback) بقيمها.
pub fn subst_vars(value: &str, vars: &HashMap<String, String>) -> Option<String> {
    let mut s = value.to_string();
    for _ in 0..10 {
        let Some(start) = s.find("var(") else { return Some(s) };
        // ابحث عن القوس المطابق
        let bytes = s.as_bytes();
        let mut depth = 0;
        let mut end = None;
        for (i, &b) in bytes.iter().enumerate().skip(start + 3) {
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
        }
        let end = end?;
        let inner = &s[start + 4..end];
        let (name, fallback) = match inner.find(',') {
            Some(c) => (inner[..c].trim(), Some(inner[c + 1..].trim())),
            None => (inner.trim(), None),
        };
        let rep = match vars.get(name) {
            Some(v) => v.clone(),
            None => fallback?.to_string(),
        };
        s.replace_range(start..=end, &rep);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body_style(html: &str, css: &str) -> Style {
        let dom = dom::parse(html);
        let casc = Cascade::new(&[css.to_string()], 1000.0, 800.0);
        let html_el = dom::find_first(&dom.document, "html").unwrap();
        let st_html = casc.compute(&html_el, &Style::default());
        let body = dom::find_first(&dom.document, "body").unwrap();
        let st_body = casc.compute(&body, &st_html);
        let p = dom::find_first(&dom.document, "p").unwrap();
        casc.compute(&p, &st_body)
    }

    #[test]
    fn cascade_specificity_and_inheritance() {
        let st = body_style(
            "<body class=x><p id=a class=c style='margin-top:4px'>hi</p></body>",
            "body{color:#102030} p{color:red} .c{color:blue} #a{font-size:20px} p{margin:10px 0 !important}",
        );
        assert_eq!(st.color, Color::rgb(0, 0, 255));
        assert_eq!(st.font_size, 20.0);
        assert_eq!(st.margin[0].px, 10.0); // important يتغلب على inline
    }

    #[test]
    fn variables() {
        let st = body_style("<body><p>hi</p></body>", ":root{--c:#112233} p{color:var(--c); width: calc(100% - var(--w, 10px))}");
        assert_eq!(st.color, Color::rgb(0x11, 0x22, 0x33));
        assert_eq!(st.width.unwrap().px, -10.0);
    }

    #[test]
    fn ua_defaults() {
        let st = body_style("<body><p>x</p></body>", "");
        assert_eq!(st.display, Display::Block);
        assert_eq!(st.margin[0].em, 1.0);
    }

    #[test]
    fn rtl_inherits() {
        let st = body_style("<body dir=rtl><p>x</p></body>", "");
        assert!(st.rtl);
    }
}
