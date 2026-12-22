//! محلل CSS: ألوان، أطوال (مع calc)، محددات، قواعد، وaوسائط @media البسيطة.

use crate::dom::{self, Node};
use std::collections::HashMap;
use std::rc::Rc;

// ───────────────────────── الألوان ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    pub const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
}

const NAMED: &[(&str, u32)] = &[
    ("black", 0x000000), ("white", 0xffffff), ("red", 0xff0000), ("green", 0x008000),
    ("blue", 0x0000ff), ("yellow", 0xffff00), ("gray", 0x808080), ("grey", 0x808080),
    ("silver", 0xc0c0c0), ("orange", 0xffa500), ("purple", 0x800080), ("pink", 0xffc0cb),
    ("brown", 0xa52a2a), ("navy", 0x000080), ("teal", 0x008080), ("maroon", 0x800000),
    ("lime", 0x00ff00), ("aqua", 0x00ffff), ("cyan", 0x00ffff), ("magenta", 0xff00ff),
    ("fuchsia", 0xff00ff), ("olive", 0x808000), ("gold", 0xffd700), ("indigo", 0x4b0082),
    ("violet", 0xee82ee), ("coral", 0xff7f50), ("crimson", 0xdc143c), ("salmon", 0xfa8072),
    ("tomato", 0xff6347), ("khaki", 0xf0e68c), ("beige", 0xf5f5dc), ("ivory", 0xfffff0),
    ("lavender", 0xe6e6fa), ("turquoise", 0x40e0d0), ("tan", 0xd2b48c), ("skyblue", 0x87ceeb),
    ("steelblue", 0x4682b4), ("royalblue", 0x4169e1), ("dodgerblue", 0x1e90ff),
    ("darkblue", 0x00008b), ("darkgreen", 0x006400), ("darkred", 0x8b0000),
    ("darkgray", 0xa9a9a9), ("darkgrey", 0xa9a9a9), ("lightgray", 0xd3d3d3),
    ("lightgrey", 0xd3d3d3), ("lightblue", 0xadd8e6), ("lightgreen", 0x90ee90),
    ("whitesmoke", 0xf5f5f5), ("gainsboro", 0xdcdcdc), ("dimgray", 0x696969),
    ("slategray", 0x708090), ("orangered", 0xff4500), ("firebrick", 0xb22222),
    ("forestgreen", 0x228b22), ("seagreen", 0x2e8b57), ("midnightblue", 0x191970),
    ("rebeccapurple", 0x663399), ("aliceblue", 0xf0f8ff), ("snow", 0xfffafa),
    ("linen", 0xfaf0e6), ("mintcream", 0xf5fffa), ("honeydew", 0xf0fff0),
];

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let h = ((h % 360.0) + 360.0) % 360.0 / 360.0;
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f32| {
        if t < 0.0 { t += 1.0 }
        if t > 1.0 { t -= 1.0 }
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

fn num_or_pct(s: &str, scale: f32) -> Option<f32> {
    let s = s.trim();
    if let Some(p) = s.strip_suffix('%') {
        p.trim().parse::<f32>().ok().map(|v| v / 100.0 * scale)
    } else {
        s.parse::<f32>().ok()
    }
}

pub fn parse_color(s: &str) -> Option<Color> {
    let s = s.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if s == "transparent" {
        return Some(Color::TRANSPARENT);
    }
    if let Some(hex) = s.strip_prefix('#') {
        let d: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|v| v as u8)).collect::<Option<_>>()?;
        return match d.len() {
            3 => Some(Color::rgb(d[0] * 17, d[1] * 17, d[2] * 17)),
            4 => Some(Color { r: d[0] * 17, g: d[1] * 17, b: d[2] * 17, a: d[3] * 17 }),
            6 => Some(Color::rgb(d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5])),
            8 => Some(Color {
                r: d[0] * 16 + d[1],
                g: d[2] * 16 + d[3],
                b: d[4] * 16 + d[5],
                a: d[6] * 16 + d[7],
            }),
            _ => None,
        };
    }
    if let Some(open) = s.find('(') {
        let name = s[..open].trim();
        let inner = s[open + 1..].trim_end().strip_suffix(')')?;
        let parts: Vec<&str> = inner
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() < 3 {
            return None;
        }
        let alpha = if parts.len() >= 4 { num_or_pct(parts[3], 1.0)?.clamp(0.0, 1.0) } else { 1.0 };
        let a = (alpha * 255.0).round() as u8;
        match name {
            "rgb" | "rgba" => {
                let c = |p: &str| num_or_pct(p, 255.0).map(|v| v.round().clamp(0.0, 255.0) as u8);
                return Some(Color { r: c(parts[0])?, g: c(parts[1])?, b: c(parts[2])?, a });
            }
            "hsl" | "hsla" => {
                let h = parts[0].trim_end_matches("deg").parse::<f32>().ok()?;
                let sat = num_or_pct(parts[1], 1.0)?.clamp(0.0, 1.0);
                let l = num_or_pct(parts[2], 1.0)?.clamp(0.0, 1.0);
                let (r, g, b) = hsl_to_rgb(h, sat, l);
                return Some(Color { r, g, b, a });
            }
            _ => return None,
        }
    }
    NAMED.iter().find(|(n, _)| *n == s).map(|(_, v)| {
        Color::rgb((v >> 16) as u8, (v >> 8) as u8, *v as u8)
    })
}

/// أول لون يظهر داخل قيمة مركبة (مثل background أو gradient).
pub fn first_color_in(value: &str) -> Option<Color> {
    let v = value.trim();
    if let Some(i) = v.find('(') {
        let head = v[..i].trim().to_ascii_lowercase();
        if head.ends_with("gradient") {
            let inner = &v[i + 1..v.rfind(')').unwrap_or(v.len())];
            for tok in split_top(inner, ',') {
                for t in split_top(tok.trim(), ' ') {
                    if let Some(c) = parse_color(&t) {
                        return Some(c);
                    }
                }
            }
            return None;
        }
    }
    for tok in split_top(v, ' ') {
        if let Some(c) = parse_color(&tok) {
            return Some(c);
        }
    }
    None
}

// ───────────────────────── الأطوال ─────────────────────────

/// طول مركّب (يدعم calc): px + نسبة + em + rem + vw + vh.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Len {
    pub px: f32,
    pub pct: f32,
    pub em: f32,
    pub rem: f32,
    pub vw: f32,
    pub vh: f32,
}

pub struct LenCtx {
    pub font: f32,
    pub pct_base: f32,
    pub vw: f32,
    pub vh: f32,
}

impl Len {
    pub fn px(v: f32) -> Len {
        Len { px: v, ..Default::default() }
    }
    pub fn resolve(&self, c: &LenCtx) -> f32 {
        self.px
            + self.pct * c.pct_base / 100.0
            + self.em * c.font
            + self.rem * 16.0
            + self.vw * c.vw / 100.0
            + self.vh * c.vh / 100.0
    }
    fn add(self, o: Len, sign: f32) -> Len {
        Len {
            px: self.px + sign * o.px,
            pct: self.pct + sign * o.pct,
            em: self.em + sign * o.em,
            rem: self.rem + sign * o.rem,
            vw: self.vw + sign * o.vw,
            vh: self.vh + sign * o.vh,
        }
    }
    fn scale(self, k: f32) -> Len {
        Len {
            px: self.px * k,
            pct: self.pct * k,
            em: self.em * k,
            rem: self.rem * k,
            vw: self.vw * k,
            vh: self.vh * k,
        }
    }
}

fn parse_unit(s: &str) -> Option<Len> {
    let s = s.trim();
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e' && false))
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(end);
    let v: f32 = num.parse().ok()?;
    let mut l = Len::default();
    match unit.to_ascii_lowercase().as_str() {
        "" => {
            if v != 0.0 {
                return None;
            }
        }
        "px" => l.px = v,
        "pt" => l.px = v * 4.0 / 3.0,
        "pc" => l.px = v * 16.0,
        "in" => l.px = v * 96.0,
        "cm" => l.px = v * 96.0 / 2.54,
        "mm" => l.px = v * 96.0 / 25.4,
        "em" => l.em = v,
        "ex" => l.em = v * 0.5,
        "ch" => l.em = v * 0.5,
        "rem" => l.rem = v,
        "%" => l.pct = v,
        "vw" | "vi" | "svw" | "dvw" | "lvw" => l.vw = v,
        "vh" | "vb" | "svh" | "dvh" | "lvh" => l.vh = v,
        "vmin" | "vmax" => l.vw = v,
        _ => return None,
    }
    Some(l)
}

struct CalcParser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> CalcParser<'a> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    // يرجع (قيمة، هل هي رقم صرف بدون وحدة)
    fn expr(&mut self) -> Option<(Len, bool)> {
        let (mut acc, mut pure) = self.term()?;
        loop {
            self.ws();
            if self.i >= self.s.len() {
                break;
            }
            let c = self.s[self.i];
            if c == b'+' || c == b'-' {
                self.i += 1;
                let (r, p2) = self.term()?;
                acc = acc.add(r, if c == b'+' { 1.0 } else { -1.0 });
                pure = pure && p2;
            } else {
                break;
            }
        }
        Some((acc, pure))
    }
    fn term(&mut self) -> Option<(Len, bool)> {
        let (mut acc, mut pure) = self.factor()?;
        loop {
            self.ws();
            if self.i >= self.s.len() {
                break;
            }
            let c = self.s[self.i];
            if c == b'*' || c == b'/' {
                self.i += 1;
                let (r, p2) = self.factor()?;
                if c == b'*' {
                    if pure {
                        acc = r.scale(acc.px);
                        pure = p2;
                    } else if p2 {
                        acc = acc.scale(r.px);
                    } else {
                        return None;
                    }
                } else if p2 && r.px != 0.0 {
                    acc = acc.scale(1.0 / r.px);
                } else {
                    return None;
                }
            } else {
                break;
            }
        }
        Some((acc, pure))
    }
    fn factor(&mut self) -> Option<(Len, bool)> {
        self.ws();
        if self.i >= self.s.len() {
            return None;
        }
        if self.s[self.i] == b'(' {
            self.i += 1;
            let r = self.expr()?;
            self.ws();
            if self.i < self.s.len() && self.s[self.i] == b')' {
                self.i += 1;
            }
            return Some(r);
        }
        let st = self.i;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c.is_ascii_alphanumeric() || c == b'.' || c == b'%' || ((c == b'-' || c == b'+') && self.i == st) {
                self.i += 1;
            } else {
                break;
            }
        }
        let tok = std::str::from_utf8(&self.s[st..self.i]).ok()?;
        let pure = tok.parse::<f32>().is_ok();
        if pure {
            return Some((Len::px(tok.parse().ok()?), true));
        }
        parse_unit(tok).map(|l| (l, false))
    }
}

pub fn parse_len(s: &str) -> Option<Len> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    if let Some(inner) = lower.strip_prefix("calc(").and_then(|r| r.strip_suffix(')')) {
        let mut p = CalcParser { s: inner.as_bytes(), i: 0 };
        return p.expr().map(|(l, _)| l);
    }
    for f in ["min(", "max(", "clamp("] {
        if let Some(inner) = lower.strip_prefix(f).and_then(|r| r.strip_suffix(')')) {
            let args: Vec<Len> = split_top(inner, ',').iter().filter_map(|a| parse_len(a)).collect();
            // تقريب: min → الأول، max → الأخير، clamp → القيمة المفضلة (الوسطى)
            return match f {
                "min(" => args.first().copied(),
                "max(" => args.last().copied(),
                _ => args.get(1).copied(),
            };
        }
    }
    parse_unit(&lower)
}

// ───────────────────────── أدوات نصية ─────────────────────────

/// تقسيم عند الفاصل على المستوى الأعلى (خارج الأقواس والاقتباسات).
pub fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut cur = String::new();
    for ch in s.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                cur.push(ch);
            }
            '(' | '[' => {
                depth += 1;
                cur.push(ch);
            }
            ')' | ']' => {
                depth -= 1;
                cur.push(ch);
            }
            c if depth == 0 && (c == sep || (sep == ' ' && c.is_whitespace())) => {
                if !(sep == ' ' && cur.is_empty()) {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !(sep == ' ' && cur.is_empty()) {
        out.push(cur);
    }
    out
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let b = css.as_bytes();
    let mut i = 0;
    let mut start = 0;
    while i + 1 < b.len() {
        if b[i] == b'/' && b[i + 1] == b'*' {
            out.push_str(&css[start..i]);
            match css[i + 2..].find("*/") {
                Some(e) => i = i + 2 + e + 2,
                None => {
                    i = b.len();
                }
            }
            start = i;
        } else {
            i += 1;
        }
    }
    if start < css.len() {
        out.push_str(&css[start..]);
    }
    out
}

/// يقسم النص إلى (مقدمة، كتلة) أو (مقدمة، None) للتعليمات المنتهية بـ ;
fn scan(css: &str) -> Vec<(String, Option<String>)> {
    let b = css.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut start = 0;
    while i < b.len() {
        match b[i] {
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'(' => {
                // url(data:...;...) قد تحتوي ; و{
                let mut d = 1;
                i += 1;
                while i < b.len() && d > 0 {
                    match b[i] {
                        b'(' => d += 1,
                        b')' => d -= 1,
                        q @ (b'"' | b'\'') => {
                            i += 1;
                            while i < b.len() && b[i] != q {
                                i += 1;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                continue;
            }
            b'{' => {
                let mut d = 1;
                let mut j = i + 1;
                while j < b.len() && d > 0 {
                    match b[j] {
                        b'{' => d += 1,
                        b'}' => d -= 1,
                        q @ (b'"' | b'\'') => {
                            j += 1;
                            while j < b.len() && b[j] != q {
                                j += 1;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                let end = if d == 0 { j - 1 } else { j };
                out.push((css[start..i].trim().to_string(), Some(css[i + 1..end.max(i + 1)].to_string())));
                i = j;
                start = i;
                continue;
            }
            b';' => {
                let pre = css[start..i].trim();
                if pre.starts_with('@') {
                    out.push((pre.to_string(), None));
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

// ───────────────────────── المحددات ─────────────────────────

#[derive(Debug, Clone)]
pub enum AttrOp {
    Exists,
    Eq(String),
    Prefix(String),
    Suffix(String),
    Contains(String),
    Word(String),
    Dash(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pseudo {
    Before,
    After,
}

#[derive(Debug, Clone, Copy)]
pub struct Nth {
    pub a: i32,
    pub b: i32,
    pub from_end: bool,
    pub of_type: bool,
}

fn parse_nth(s: &str) -> Option<(i32, i32)> {
    let t: String = s.trim().to_ascii_lowercase().replace(' ', "");
    match t.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Some(pos) = t.find('n') {
        let a_s = &t[..pos];
        let a = match a_s {
            "" | "+" => 1,
            "-" => -1,
            x => x.parse().ok()?,
        };
        let b_s = &t[pos + 1..];
        let b = if b_s.is_empty() { 0 } else { b_s.trim_start_matches('+').parse().ok()? };
        Some((a, b))
    } else {
        Some((0, t.parse().ok()?))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Simple {
    pub pseudo: Option<Pseudo>,
    pub nth: Vec<Nth>,
    pub empty: bool,
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, AttrOp)>,
    pub first_child: bool,
    pub last_child: bool,
    pub only_child: bool,
    pub root: bool,
    pub nots: Vec<Simple>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Comb {
    Descendant,
    Child,
    Adjacent,
    Sibling,
}

#[derive(Debug, Clone)]
pub struct Complex {
    pub parts: Vec<(Comb, Simple)>, // parts[i].0 = العلاقة بين parts[i-1] و parts[i]
}

impl Complex {
    pub fn specificity(&self) -> (u32, u32, u32) {
        let mut s = (0, 0, 0);
        for (_, p) in &self.parts {
            fn add(s: &mut (u32, u32, u32), p: &Simple) {
                if p.id.is_some() {
                    s.0 += 1;
                }
                s.1 += p.classes.len() as u32 + p.attrs.len() as u32
                    + p.first_child as u32 + p.last_child as u32 + p.only_child as u32 + p.root as u32 + p.nth.len() as u32 + p.empty as u32;
                if p.tag.is_some() {
                    s.2 += 1;
                }
                if p.pseudo.is_some() {
                    s.2 += 1;
                }
                for n in &p.nots {
                    add(s, n);
                }
            }
            add(&mut s, p);
        }
        s
    }
}

fn ident_end(s: &str) -> usize {
    s.char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '-' || *c == '_' || !c.is_ascii()))
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

fn unescape_ident(s: &str) -> String {
    s.replace('\\', "")
}

fn parse_simple(s: &str) -> Option<Simple> {
    let mut sel = Simple::default();
    let mut rest = s;
    if rest.is_empty() {
        return None;
    }
    // وسم أو *
    if rest.starts_with('*') {
        rest = &rest[1..];
    } else if !rest.starts_with(['.', '#', '[', ':']) {
        let e = ident_end(rest);
        if e == 0 {
            return None;
        }
        sel.tag = Some(rest[..e].to_ascii_lowercase());
        rest = &rest[e..];
    }
    while !rest.is_empty() {
        let c = rest.chars().next()?;
        match c {
            '.' => {
                let r = &rest[1..];
                let e = ident_end(r);
                if e == 0 {
                    return None;
                }
                sel.classes.push(unescape_ident(&r[..e]));
                rest = &r[e..];
            }
            '#' => {
                let r = &rest[1..];
                let e = ident_end(r);
                if e == 0 {
                    return None;
                }
                sel.id = Some(unescape_ident(&r[..e]));
                rest = &r[e..];
            }
            '[' => {
                let end = rest.find(']')?;
                let inner = &rest[1..end];
                rest = &rest[end + 1..];
                let ops = ["~=", "|=", "^=", "$=", "*=", "="];
                let mut found = None;
                for op in ops {
                    if let Some(p) = inner.find(op) {
                        found = Some((p, op));
                        break;
                    }
                }
                match found {
                    None => sel.attrs.push((inner.trim().to_ascii_lowercase(), AttrOp::Exists)),
                    Some((p, op)) => {
                        let name = inner[..p].trim().to_ascii_lowercase();
                        let mut val = inner[p + op.len()..].trim();
                        // أزل علامة الحساسية i/s
                        if let Some(v) = val.strip_suffix(" i").or_else(|| val.strip_suffix(" s")) {
                            val = v.trim();
                        }
                        let val = val.trim_matches(|c| c == '"' || c == '\'').to_string();
                        let op = match op {
                            "=" => AttrOp::Eq(val),
                            "~=" => AttrOp::Word(val),
                            "|=" => AttrOp::Dash(val),
                            "^=" => AttrOp::Prefix(val),
                            "$=" => AttrOp::Suffix(val),
                            _ => AttrOp::Contains(val),
                        };
                        sel.attrs.push((name, op));
                    }
                }
            }
            ':' => {
                let double = rest.starts_with("::");
                let r = if double { &rest[2..] } else { &rest[1..] };
                let e = ident_end(r);
                let name = r[..e].to_ascii_lowercase();
                let mut after = &r[e..];
                if double && !matches!(name.as_str(), "before" | "after") {
                    return None; // عناصر زائفة غير مدعومة
                }
                match name.as_str() {
                    "before" => sel.pseudo = Some(Pseudo::Before),
                    "after" => sel.pseudo = Some(Pseudo::After),
                    "empty" => sel.empty = true,
                    "first-of-type" => sel.nth.push(Nth { a: 0, b: 1, from_end: false, of_type: true }),
                    "last-of-type" => sel.nth.push(Nth { a: 0, b: 1, from_end: true, of_type: true }),
                    "only-of-type" => {
                        sel.nth.push(Nth { a: 0, b: 1, from_end: false, of_type: true });
                        sel.nth.push(Nth { a: 0, b: 1, from_end: true, of_type: true });
                    }
                    "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                        if !after.starts_with('(') {
                            return None;
                        }
                        let close = after.find(')')?;
                        let inner = &after[1..close];
                        let inner = inner.split(" of ").next().unwrap_or(inner);
                        let (a, b) = parse_nth(inner)?;
                        sel.nth.push(Nth { a, b, from_end: name.contains("last"), of_type: name.ends_with("of-type") });
                        after = &after[close + 1..];
                    }
                    "checked" => sel.attrs.push(("checked".into(), AttrOp::Exists)),
                    "disabled" => sel.attrs.push(("disabled".into(), AttrOp::Exists)),
                    "enabled" => sel.nots.push(Simple { attrs: vec![("disabled".into(), AttrOp::Exists)], ..Default::default() }),
                    "required" => sel.attrs.push(("required".into(), AttrOp::Exists)),
                    _ => {}
                }
                match name.as_str() {
                    "before" | "after" | "empty" | "first-of-type" | "last-of-type" | "only-of-type" | "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" | "checked" | "disabled" | "enabled" | "required" => {}
                    "first-child" => sel.first_child = true,
                    "last-child" => sel.last_child = true,
                    "only-child" => sel.only_child = true,
                    "root" => sel.root = true,
                    "link" | "any-link" => sel.attrs.push(("href".into(), AttrOp::Exists)),
                    "not" => {
                        if !after.starts_with('(') {
                            return None;
                        }
                        let close = after.find(')')?;
                        let inner = &after[1..close];
                        for part in inner.split(',') {
                            sel.nots.push(parse_simple(part.trim())?);
                        }
                        after = &after[close + 1..];
                    }
                    "is" | "where" => {
                        // تقريب: نتجاهل القيد (يطابق دائمًا)
                        if after.starts_with('(') {
                            let close = after.find(')')?;
                            after = &after[close + 1..];
                        }
                    }
                    _ => return None, // :hover :focus :nth-child ... غير مدعومة
                }
                rest = after;
            }
            _ => return None,
        }
    }
    Some(sel)
}

pub fn parse_selector(s: &str) -> Option<Complex> {
    let mut parts: Vec<(Comb, Simple)> = Vec::new();
    let mut cur = String::new();
    let mut pending: Option<Comb> = None;
    let mut depth = 0i32;
    fn push(cur: &mut String, parts: &mut Vec<(Comb, Simple)>, pending: &mut Option<Comb>) -> Option<()> {
        if cur.is_empty() {
            return Some(());
        }
        let simple = parse_simple(cur)?;
        let comb = if parts.is_empty() {
            if pending.is_some() {
                return None; // علاقة في بداية المحدد
            }
            Comb::Descendant
        } else {
            pending.take().unwrap_or(Comb::Descendant)
        };
        parts.push((comb, simple));
        cur.clear();
        Some(())
    }
    for c in s.trim().chars() {
        if depth == 0 && (c.is_whitespace() || matches!(c, '>' | '+' | '~')) {
            push(&mut cur, &mut parts, &mut pending)?;
            match c {
                '>' => pending = Some(Comb::Child),
                '+' => pending = Some(Comb::Adjacent),
                '~' => pending = Some(Comb::Sibling),
                _ => {}
            }
            continue;
        }
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        cur.push(c);
    }
    push(&mut cur, &mut parts, &mut pending)?;
    if pending.is_some() || parts.is_empty() {
        return None;
    }
    Some(Complex { parts })
}

fn simple_matches(s: &Simple, el: &Node) -> bool {
    if let Some(t) = &s.tag {
        if dom::tag(el) != Some(t.as_str()) {
            return false;
        }
    }
    if let Some(id) = &s.id {
        if dom::attr(el, "id").as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    if !s.classes.is_empty() {
        let cls = dom::attr(el, "class").unwrap_or_default();
        for c in &s.classes {
            if !cls.split_whitespace().any(|x| x == c) {
                return false;
            }
        }
    }
    for (name, op) in &s.attrs {
        let Some(v) = dom::attr(el, name) else { return false };
        let ok = match op {
            AttrOp::Exists => true,
            AttrOp::Eq(x) => &v == x,
            AttrOp::Prefix(x) => !x.is_empty() && v.starts_with(x.as_str()),
            AttrOp::Suffix(x) => !x.is_empty() && v.ends_with(x.as_str()),
            AttrOp::Contains(x) => !x.is_empty() && v.contains(x.as_str()),
            AttrOp::Word(x) => v.split_whitespace().any(|w| w == x),
            AttrOp::Dash(x) => v == *x || v.starts_with(&format!("{x}-")),
        };
        if !ok {
            return false;
        }
    }
    if s.root && dom::tag(el) != Some("html") {
        return false;
    }
    if s.first_child || s.last_child || s.only_child {
        let (i, n) = dom::element_index(el);
        if (s.first_child && i != 0) || (s.last_child && i + 1 != n) || (s.only_child && n != 1) {
            return false;
        }
    }
    for n in &s.nots {
        if simple_matches(n, el) {
            return false;
        }
    }
    if s.empty && !dom::is_empty_element(el) {
        return false;
    }
    for nth in &s.nth {
        let (i, n) = if nth.of_type { dom::element_index_of_type(el) } else { dom::element_index(el) };
        let pos = if nth.from_end { (n - i) as i32 } else { i as i32 + 1 };
        let ok = if nth.a == 0 { pos == nth.b } else { (pos - nth.b) % nth.a == 0 && (pos - nth.b) / nth.a >= 0 };
        if !ok {
            return false;
        }
    }
    true
}

pub fn parse_selector_list(s: &str) -> Option<Vec<Complex>> {
    let mut out = Vec::new();
    for part in split_top(s, ',') {
        out.push(parse_selector(&part)?);
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn matches_any(list: &[Complex], el: &Node) -> bool {
    list.iter().any(|c| complex_matches(&c.parts, c.parts.len() - 1, el))
}

fn complex_matches(parts: &[(Comb, Simple)], idx: usize, el: &Node) -> bool {
    if !simple_matches(&parts[idx].1, el) {
        return false;
    }
    if idx == 0 {
        return true;
    }
    match parts[idx].0 {
        Comb::Child => match dom::parent(el) {
            Some(p) if dom::is_element(&p) => complex_matches(parts, idx - 1, &p),
            _ => false,
        },
        Comb::Descendant => {
            let mut cur = dom::parent(el);
            while let Some(p) = cur {
                if dom::is_element(&p) && complex_matches(parts, idx - 1, &p) {
                    return true;
                }
                cur = dom::parent(&p);
            }
            false
        }
        Comb::Adjacent => match dom::prev_element_sibling(el) {
            Some(p) => complex_matches(parts, idx - 1, &p),
            None => false,
        },
        Comb::Sibling => {
            let mut cur = dom::prev_element_sibling(el);
            while let Some(p) = cur {
                if complex_matches(parts, idx - 1, &p) {
                    return true;
                }
                cur = dom::prev_element_sibling(&p);
            }
            false
        }
    }
}

// ───────────────────────── القواعد ─────────────────────────

#[derive(Debug, Clone)]
pub struct Decl {
    pub name: String,
    pub value: String,
    pub important: bool,
}

pub fn parse_decls(body: &str) -> Vec<Decl> {
    let mut out = Vec::new();
    for part in split_top(body, ';') {
        let Some(c) = part.find(':') else { continue };
        let name = part[..c].trim().to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        let mut value = part[c + 1..].trim().to_string();
        let mut important = false;
        let low = value.to_ascii_lowercase();
        if let Some(p) = low.rfind("!important") {
            value = value[..p].trim().to_string();
            important = true;
        }
        if value.is_empty() {
            continue;
        }
        out.push(Decl { name, value, important });
    }
    out
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub selector: Complex,
    pub pseudo: Option<Pseudo>,
    pub spec: (u32, u32, u32),
    pub decls: Rc<Vec<Decl>>,
    pub order: usize,
    pub author: bool,
}

fn eval_media(q: &str, vw: f32, vh: f32) -> bool {
    let q = q.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    for alt in q.split(',') {
        let alt = alt.trim();
        let mut ok = true;
        let alt = alt.strip_prefix("only ").unwrap_or(alt);
        let (neg, alt) = match alt.strip_prefix("not ") {
            Some(r) => (true, r),
            None => (false, alt),
        };
        for cond in alt.split(" and ") {
            let cond = cond.trim();
            if cond == "screen" || cond == "all" || cond.is_empty() {
                continue;
            }
            if cond == "print" || cond == "speech" {
                ok = false;
                continue;
            }
            if let Some(inner) = cond.strip_prefix('(').and_then(|c| c.strip_suffix(')')) {
                let Some((k, v)) = inner.split_once(':') else {
                    ok = false;
                    continue;
                };
                let k = k.trim();
                let v = v.trim();
                let l = parse_len(v).map(|l| l.resolve(&LenCtx { font: 16.0, pct_base: vw, vw, vh }));
                ok &= match (k, l) {
                    ("min-width", Some(x)) => vw >= x,
                    ("max-width", Some(x)) => vw <= x,
                    ("min-height", Some(x)) => vh >= x,
                    ("max-height", Some(x)) => vh <= x,
                    ("prefers-color-scheme", _) => v == "light",
                    ("prefers-reduced-motion", _) => v == "reduce",
                    ("min-resolution", _) | ("-webkit-min-device-pixel-ratio", _) => false,
                    ("orientation", _) => (v == "landscape") == (vw >= vh),
                    _ => false,
                };
            } else {
                ok = false;
            }
        }
        if ok != neg {
            return true;
        }
    }
    false
}

pub fn parse_stylesheet(css: &str, author: bool, vw: f32, vh: f32, order: &mut usize, out: &mut Vec<Rule>) {
    let css = strip_comments(css);
    parse_block(&css, author, vw, vh, order, out, 0);
}

fn parse_block(css: &str, author: bool, vw: f32, vh: f32, order: &mut usize, out: &mut Vec<Rule>, depth: u32) {
    if depth > 4 {
        return;
    }
    for (prelude, body) in scan(css) {
        let Some(body) = body else { continue };
        if let Some(at) = prelude.strip_prefix('@') {
            let name_end = at.find(|c: char| c.is_whitespace() || c == '(').unwrap_or(at.len());
            let name = at[..name_end].to_ascii_lowercase();
            let args = at[name_end..].trim();
            match name.as_str() {
                "media" => {
                    if eval_media(args, vw, vh) {
                        parse_block(&body, author, vw, vh, order, out, depth + 1);
                    }
                }
                "supports" | "layer" | "container" => {
                    if name == "supports" || name == "layer" {
                        parse_block(&body, author, vw, vh, order, out, depth + 1);
                    }
                }
                _ => {}
            }
            continue;
        }
        let decls = Rc::new(parse_decls(&body));
        if decls.is_empty() {
            continue;
        }
        for sel_text in split_top(&prelude, ',') {
            if let Some(sel) = parse_selector(&sel_text) {
                let spec = sel.specificity();
                *order += 1;
                let pseudo = sel.parts.last().and_then(|p| p.1.pseudo);
                out.push(Rule { selector: sel, pseudo, spec, decls: decls.clone(), order: *order, author });
            }
        }
    }
}

/// فهرس للقواعد حسب أحد مفاتيح العنصر الأيمن لتسريع المطابقة.
#[derive(Default)]
pub struct RuleIndex {
    pub rules: Vec<Rule>,
    by_id: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_tag: HashMap<String, Vec<usize>>,
    other: Vec<usize>,
}

impl RuleIndex {
    pub fn build(rules: Vec<Rule>) -> RuleIndex {
        let mut idx = RuleIndex { rules, ..Default::default() };
        for (i, r) in idx.rules.iter().enumerate() {
            let last = &r.selector.parts.last().unwrap().1;
            if let Some(id) = &last.id {
                idx.by_id.entry(id.clone()).or_default().push(i);
            } else if let Some(c) = last.classes.first() {
                idx.by_class.entry(c.clone()).or_default().push(i);
            } else if let Some(t) = &last.tag {
                idx.by_tag.entry(t.clone()).or_default().push(i);
            } else {
                idx.other.push(i);
            }
        }
        idx
    }

    /// القواعد المطابقة للعنصر (غير مرتبة).
    pub fn matching(&self, el: &Node, pseudo: Option<Pseudo>) -> Vec<&Rule> {
        let mut cands: Vec<usize> = self.other.clone();
        if let Some(t) = dom::tag(el) {
            if let Some(v) = self.by_tag.get(t) {
                cands.extend(v);
            }
        }
        if let Some(id) = dom::attr(el, "id") {
            if let Some(v) = self.by_id.get(&id) {
                cands.extend(v);
            }
        }
        if let Some(cls) = dom::attr(el, "class") {
            for c in cls.split_whitespace() {
                if let Some(v) = self.by_class.get(c) {
                    cands.extend(v);
                }
            }
        }
        cands.sort_unstable();
        cands.dedup();
        cands
            .into_iter()
            .map(|i| &self.rules[i])
            .filter(|r| r.pseudo == pseudo && complex_matches(&r.selector.parts, r.selector.parts.len() - 1, el))
            .collect()
    }
}

/// يستخرج تعريفات @font-face: (اسم العائلة، [(رابط، صيغة)]).
pub fn font_faces(css: &str) -> Vec<(String, Vec<(String, String)>)> {
    let css = strip_comments(css);
    let mut out = Vec::new();
    let mut rest = css.as_str();
    while let Some(i) = rest.find("@font-face") {
        let after = &rest[i + 10..];
        let Some(open) = after.find('{') else { break };
        let Some(close) = after[open..].find('}') else { break };
        let body = &after[open + 1..open + close];
        let decls = parse_decls(body);
        let fam = decls.iter().find(|d| d.name == "font-family").map(|d| d.value.trim().trim_matches(|c| c == '"' || c == '\'').to_string());
        let src = decls.iter().find(|d| d.name == "src").map(|d| d.value.clone());
        if let (Some(f), Some(src)) = (fam, src) {
            let mut urls = Vec::new();
            for part in split_top(&src, ',') {
                let l = part.to_ascii_lowercase();
                let Some(u) = l.find("url(") else { continue };
                let orig = &part[u + 4..];
                let Some(e) = orig.find(')') else { continue };
                let url = orig[..e].trim().trim_matches(|c| c == '"' || c == '\'').to_string();
                let fmt = l.find("format(").and_then(|f| {
                    let r = &l[f + 7..];
                    r.find(')').map(|e| r[..e].trim().trim_matches(|c| c == '"' || c == '\'').to_string())
                });
                urls.push((url, fmt.unwrap_or_default()));
            }
            out.push((f, urls));
        }
        rest = &after[open + close..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("#fff"), Some(Color::rgb(255, 255, 255)));
        assert_eq!(parse_color("#1a2b3c"), Some(Color::rgb(0x1a, 0x2b, 0x3c)));
        assert_eq!(parse_color("rgb(10, 20, 30)"), Some(Color::rgb(10, 20, 30)));
        assert_eq!(parse_color("rgb(10 20 30 / 50%)").map(|c| c.a), Some(128));
        assert_eq!(parse_color("hsl(0, 100%, 50%)"), Some(Color::rgb(255, 0, 0)));
        assert_eq!(parse_color("Red"), Some(Color::rgb(255, 0, 0)));
        assert_eq!(parse_color("nonsense"), None);
    }

    #[test]
    fn lengths_and_calc() {
        let c = LenCtx { font: 20.0, pct_base: 400.0, vw: 1000.0, vh: 800.0 };
        assert_eq!(parse_len("12px").unwrap().resolve(&c), 12.0);
        assert_eq!(parse_len("2em").unwrap().resolve(&c), 40.0);
        assert_eq!(parse_len("1.5rem").unwrap().resolve(&c), 24.0);
        assert_eq!(parse_len("50%").unwrap().resolve(&c), 200.0);
        assert_eq!(parse_len("calc(100% - 40px)").unwrap().resolve(&c), 360.0);
        assert_eq!(parse_len("calc(2 * (10px + 5px))").unwrap().resolve(&c), 30.0);
        assert_eq!(parse_len("10vw").unwrap().resolve(&c), 100.0);
        assert!(parse_len("auto").is_none());
    }

    #[test]
    fn selectors_parse() {
        let s = parse_selector("div.card > a:first-child").unwrap();
        assert_eq!(s.parts.len(), 2);
        assert_eq!(s.parts[1].0, Comb::Child);
        assert!(parse_selector("a:hover").is_none());
        assert!(parse_selector("p::selection").is_none());
        assert_eq!(parse_selector("p::before").unwrap().parts[0].1.pseudo, Some(Pseudo::Before));
        assert_eq!(parse_selector("li:nth-child(2n+1)").unwrap().parts[0].1.nth.len(), 1);
        let s = parse_selector("ul li a[href^='http']").unwrap();
        assert_eq!(s.parts.len(), 3);
        assert_eq!(s.parts[1].0, Comb::Descendant);
        assert_eq!(s.specificity(), (0, 1, 3));
        let s = parse_selector("h1 + p").unwrap();
        assert_eq!(s.parts[1].0, Comb::Adjacent);
    }

    #[test]
    fn stylesheet_and_media() {
        let mut order = 0;
        let mut rules = Vec::new();
        parse_stylesheet(
            "a{color:red} @media (max-width: 600px){ b{color:blue} } @media print{ i{color:green} } \
             /* c */ p, .x{margin:0 !important}",
            true, 1000.0, 800.0, &mut order, &mut rules,
        );
        let sel: Vec<_> = rules.iter().map(|r| r.selector.parts.len()).collect();
        assert_eq!(rules.len(), 3); // a, p, .x  (b و i مستبعدان)
        assert_eq!(sel, vec![1, 1, 1]);
        assert!(rules[1].decls[0].important);
    }

    #[test]
    fn decls_with_semicolons_in_urls() {
        let d = parse_decls("background:url(data:image/png;base64,AAA); color: red");
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].name, "color");
    }
}
