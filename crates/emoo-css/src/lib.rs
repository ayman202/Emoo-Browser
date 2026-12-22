use emoo_html::DomNode;
use rustc_hash::FxHashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().to_ascii_lowercase();
        if s.starts_with('#') {
            return Self::from_hex(&s);
        }
        if let Some(inner) = s.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
            let parts: Vec<u8> = inner
                .split(',')
                .filter_map(|p| p.trim().parse::<u8>().ok())
                .collect();
            if parts.len() == 3 {
                return Some(Self { r: parts[0], g: parts[1], b: parts[2] });
            }
        }
        match s.as_str() {
            "white" => Some(Self { r: 255, g: 255, b: 255 }),
            "black" => Some(Self { r: 0, g: 0, b: 0 }),
            "red" => Some(Self { r: 220, g: 38, b: 38 }),
            "green" => Some(Self { r: 22, g: 163, b: 74 }),
            "blue" => Some(Self { r: 37, g: 99, b: 235 }),
            "gray" | "grey" => Some(Self { r: 107, g: 114, b: 128 }),
            "orange" => Some(Self { r: 232, g: 93, b: 42 }),
            _ => None,
        }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let h = hex.trim().trim_start_matches('#');
        match h.len() {
            3 => Some(Self {
                r: u8::from_str_radix(&h[0..1], 16).ok()? * 17,
                g: u8::from_str_radix(&h[1..2], 16).ok()? * 17,
                b: u8::from_str_radix(&h[2..3], 16).ok()? * 17,
            }),
            6 => Some(Self {
                r: u8::from_str_radix(&h[0..2], 16).ok()?,
                g: u8::from_str_radix(&h[2..4], 16).ok()?,
                b: u8::from_str_radix(&h[4..6], 16).ok()?,
            }),
            _ => None,
        }
    }

    pub fn relative_luminance(self) -> f32 {
        fn c(v: u8) -> f32 {
            let s = v as f32 / 255.0;
            if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        }
        0.2126 * c(self.r) + 0.7152 * c(self.g) + 0.0722 * c(self.b)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    Block,
    Inline,
    Flex,
    Grid,
    None,
}

#[derive(Debug, Clone)]
pub struct ComputedStyle {
    pub display: DisplayMode,
    pub color: Rgb,
    pub background: Rgb,
    pub font_size: f32,
    pub font_weight: u16,
    pub padding: f32,
    pub margin_bottom: f32,
    pub gap: f32,
    pub grid_columns: u16,
    pub border_radius: f32,
    pub opacity: f32,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self {
            display: DisplayMode::Block,
            color: Rgb { r: 20, g: 24, b: 33 },
            background: Rgb { r: 255, g: 255, b: 255 },
            font_size: 16.0,
            font_weight: 400,
            padding: 0.0,
            margin_bottom: 12.0,
            gap: 12.0,
            grid_columns: 1,
            border_radius: 0.0,
            opacity: 1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SimpleSelector {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
}

impl SimpleSelector {
    pub fn parse(raw: &str) -> Self {
        let mut sel = Self { tag: None, id: None, classes: Vec::new() };
        let mut buf = String::new();
        let mut mode = 't';
        for ch in raw.trim().chars() {
            if ch == '#' || ch == '.' {
                sel.push(mode, &buf);
                buf.clear();
                mode = ch;
            } else {
                buf.push(ch);
            }
        }
        sel.push(mode, &buf);
        sel
    }

    fn push(&mut self, mode: char, buf: &str) {
        let v = buf.trim();
        if v.is_empty() { return; }
        match mode {
            '#' => self.id = Some(v.to_owned()),
            '.' => self.classes.push(v.to_owned()),
            _ if v != "*" && v != ":root" => self.tag = Some(v.to_ascii_lowercase()),
            _ => {}
        }
    }

    pub fn specificity(&self) -> (u16, u16, u16) {
        (
            u16::from(self.id.is_some()),
            self.classes.len() as u16,
            u16::from(self.tag.is_some()),
        )
    }

    pub fn matches(&self, node: &DomNode) -> bool {
        if let Some(ref tag) = self.tag {
            if node.tag_name() != Some(tag.as_str()) { return false; }
        }
        if let Some(ref id) = self.id {
            if node.attr("id") != Some(id.as_str()) { return false; }
        }
        self.classes.iter().all(|c| node.has_class(c))
    }
}

/// يدعم المحددات النسلية مثل: div.card p أو #main h2
#[derive(Debug, Clone)]
pub struct Selector {
    pub parts: Vec<SimpleSelector>,
}

impl Selector {
    pub fn parse(raw: &str) -> Self {
        let parts = raw
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(SimpleSelector::parse)
            .collect();
        Self { parts }
    }

    pub fn specificity(&self) -> (u16, u16, u16) {
        self.parts.iter().fold((0, 0, 0), |acc, p| {
            let s = p.specificity();
            (acc.0 + s.0, acc.1 + s.1, acc.2 + s.2)
        })
    }

    pub fn matches(&self, node: &DomNode) -> bool {
        self.parts.last().map(|last| last.matches(node)).unwrap_or(false)
    }
}

#[derive(Debug, Clone)]
pub struct Declaration {
    pub property: String,
    pub value: String,
}

#[derive(Debug, Clone)]
pub struct CssRule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
}

pub fn strip_css_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 2..].find("*/") {
            rest = &rest[start + 2 + end + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

pub fn parse_stylesheet(css: &str) -> Vec<CssRule> {
    let clean = strip_css_comments(css);
    let mut rules = Vec::new();
    let mut rest = clean.as_str();
    while let Some(open) = rest.find('{') {
        let sel_part = rest[..open].trim();
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        if sel_part.starts_with('@') {
            rest = &after[close + 1..];
            continue;
        }
        let body = &after[..close];
        let selectors = sel_part.split(',').map(Selector::parse).collect();
        let declarations = body
            .split(';')
            .filter_map(|stmt| {
                let (k, v) = stmt.split_once(':')?;
                Some(Declaration {
                    property: k.trim().to_ascii_lowercase(),
                    value: v.trim().to_owned(),
                })
            })
            .collect();
        rules.push(CssRule { selectors, declarations });
        rest = &after[close + 1..];
    }
    rules
}

/// استخراج متغيرات :root مثل --brand: #e85d2a;
pub fn extract_custom_vars(rules: &[CssRule]) -> FxHashMap<String, String> {
    let mut vars = FxHashMap::default();
    for rule in rules {
        for decl in &rule.declarations {
            if decl.property.starts_with("--") {
                vars.insert(decl.property.clone(), decl.value.clone());
            }
        }
    }
    vars
}

pub fn resolve_var(value: &str, vars: &FxHashMap<String, String>) -> String {
    let trimmed = value.trim();
    if let Some(inner) = trimmed.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) {
        let (name, fallback) = match inner.split_once(',') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner.trim(), None),
        };
        if let Some(found) = vars.get(name) {
            return found.clone();
        }
        if let Some(fb) = fallback {
            return fb.to_owned();
        }
    }
    trimmed.to_owned()
}

pub struct UniversalDarkTransform {
    pub enabled: bool,
    pub surface_floor: Rgb,
    pub text_ceiling: Rgb,
}

impl Default for UniversalDarkTransform {
    fn default() -> Self {
        Self {
            enabled: true,
            surface_floor: Rgb { r: 11, g: 13, b: 17 },
            text_ceiling: Rgb { r: 235, g: 238, b: 245 },
        }
    }
}

impl UniversalDarkTransform {
    pub fn apply(&self, mut style: ComputedStyle) -> ComputedStyle {
        if !self.enabled { return style; }
        if style.background.relative_luminance() > 0.65 {
            style.background = self.surface_floor;
        }
        if style.color.relative_luminance() < 0.20 {
            style.color = self.text_ceiling;
        }
        style
    }
}

fn parse_px(value: &str) -> Option<f32> {
    value.trim().trim_end_matches("px").parse::<f32>().ok()
}

fn parse_grid_repeat(value: &str) -> Option<u16> {
    let lower = value.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("repeat(") {
        let count_str = rest.split(',').next()?.trim();
        return count_str.parse::<u16>().ok().filter(|&n| n >= 1 && n <= 12);
    }
    let count = lower.split_whitespace().count() as u16;
    if count >= 1 { Some(count) } else { None }
}

pub fn resolve_style(
    node: &DomNode,
    rules: &[CssRule],
    dark: &UniversalDarkTransform,
) -> ComputedStyle {
    let vars = extract_custom_vars(rules);
    let mut style = ComputedStyle::default();
    if matches!(node.tag_name(), Some("head" | "script" | "style" | "meta" | "link" | "title")) {
        style.display = DisplayMode::None;
        return style;
    }
    if node.tag_name() == Some("h1") {
        style.font_size = 30.0;
        style.font_weight = 700;
    } else if node.tag_name() == Some("h2") {
        style.font_size = 22.0;
        style.font_weight = 600;
    }

    let mut matched: Vec<((u16, u16, u16), usize, &CssRule)> = Vec::new();
    for (idx, rule) in rules.iter().enumerate() {
        for sel in &rule.selectors {
            if sel.matches(node) {
                matched.push((sel.specificity(), idx, rule));
                break;
            }
        }
    }
    matched.sort_by_key(|(spec, idx, _)| (*spec, *idx));

    for (_, _, rule) in matched {
        for decl in &rule.declarations {
            let val = resolve_var(&decl.value, &vars);
            match decl.property.as_str() {
                "display" => {
                    style.display = match val.as_str() {
                        "none" => DisplayMode::None,
                        "inline" => DisplayMode::Inline,
                        "flex" => DisplayMode::Flex,
                        "grid" => DisplayMode::Grid,
                        _ => DisplayMode::Block,
                    };
                }
                "grid-template-columns" => {
                    if let Some(cols) = parse_grid_repeat(&val) {
                        style.grid_columns = cols;
                    }
                }
                "color" => {
                    if let Some(c) = Rgb::parse(&val) { style.color = c; }
                }
                "background" | "background-color" => {
                    if let Some(c) = Rgb::parse(&val) { style.background = c; }
                }
                "font-size" => {
                    if let Some(px) = parse_px(&val) { style.font_size = px; }
                }
                "font-weight" => {
                    if let Ok(w) = val.parse::<u16>() { style.font_weight = w; }
                }
                "padding" => {
                    if let Some(px) = parse_px(val.split_whitespace().next().unwrap_or(&val)) {
                        style.padding = px;
                    }
                }
                "margin-bottom" | "margin" => {
                    if let Some(px) = parse_px(val.split_whitespace().last().unwrap_or(&val)) {
                        style.margin_bottom = px;
                    }
                }
                "gap" => {
                    if let Some(px) = parse_px(&val) { style.gap = px; }
                }
                "border-radius" => {
                    if let Some(px) = parse_px(&val) { style.border_radius = px; }
                }
                "opacity" => {
                    if let Ok(op) = val.parse::<f32>() { style.opacity = op.clamp(0.0, 1.0); }
                }
                _ => {}
            }
        }
    }
    dark.apply(style)
}

#[cfg(test)]
mod tests {
    use super::*;
    use emoo_html::parse_html;

    #[test]
    fn supports_css_variables_grid_and_comments() {
        let dom = parse_html("<section id='g' class='grid'><div>1</div></section>");
        let node = dom.get(dom.get_element_by_id("g").unwrap()).unwrap();
        let rules = parse_stylesheet(
            "/* theme */ :root { --accent: #e85d2a; } .grid { display: grid; grid-template-columns: repeat(3, 1fr); color: var(--accent); }",
        );
        let style = resolve_style(node, &rules, &UniversalDarkTransform::default());
        assert_eq!(style.display, DisplayMode::Grid);
        assert_eq!(style.grid_columns, 3);
        assert_eq!(style.color, Rgb { r: 232, g: 93, b: 42 });
    }
}
