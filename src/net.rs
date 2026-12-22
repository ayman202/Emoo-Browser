//! الشبكة: جلب الصفحات وملفات CSS، وتحويل نص شريط العنوان إلى رابط.

use crate::dom;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use url::Url;

pub const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 RustBrowser/0.3";
const HOME_HTML: &str = include_str!("home.html");
const MAX_BODY: usize = 12 * 1024 * 1024;

pub struct DecodedImage {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// كثافة البكسل: 1 للصور العادية، 2 لـ SVG المرسوم بدقة مضاعفة.
    pub density: f32,
}

pub struct FontData {
    pub css_name: String,
    pub data: Vec<u8>,
}

pub struct Fetched {
    pub url: String,
    pub html: String,
    /// نص كل ملف CSS خارجي حسب الرابط المطلق.
    pub sheets: HashMap<String, String>,
    /// الصور المفكوكة حسب الرابط المطلق (أو نص data: نفسه).
    pub images: HashMap<String, Arc<DecodedImage>>,
    /// نصوص ملفات JavaScript الخارجية حسب الرابط المطلق.
    pub scripts: HashMap<String, String>,
    pub fonts: Vec<std::sync::Arc<FontData>>,
}

impl Fetched {
    pub fn simple(url: &str, html: String) -> Fetched {
        Fetched { url: url.to_string(), html, sheets: HashMap::new(), images: HashMap::new(), scripts: HashMap::new(), fonts: Vec::new() }
    }
}

/// هل نوع السكربت JavaScript تقليدي (وليس module أو JSON أو قالب)؟
pub fn is_classic_script(n: &dom::Node) -> bool {
    if dom::attr(n, "nomodule").is_some() {
        return false;
    }
    match dom::attr(n, "type").map(|t| t.trim().to_ascii_lowercase()) {
        None => true,
        Some(t) => t.is_empty() || matches!(t.as_str(), "text/javascript" | "application/javascript" | "text/ecmascript" | "application/ecmascript" | "text/jscript"),
    }
}

/// مفتاح الصورة: رابط مطلق، أو نص data: كما هو.
pub fn image_key(base: &str, src: &str) -> Option<String> {
    let s = src.trim();
    if s.starts_with("data:image/") {
        return Some(s.to_string());
    }
    resolve(base, s)
}

/// ترسم SVG إلى صورة نقطية بدقة مضاعفة.
pub fn rasterize_svg(data: &[u8], fallback: Option<(f32, f32)>) -> Option<DecodedImage> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &opt, &resvg::usvg::Resolvers::default()).ok()?;
    let size = tree.size();
    let (mut w, mut h) = (size.width(), size.height());
    if (w < 1.0 || h < 1.0) && fallback.is_some() {
        (w, h) = fallback.unwrap();
    }
    if w < 1.0 || h < 1.0 {
        return None;
    }
    let mut k = 2.0f32;
    let maxd = w.max(h) * k;
    if maxd > 1600.0 {
        k = 1600.0 / w.max(h);
    }
    let (pw, ph) = ((w * k).ceil().max(1.0) as u32, (h * k).ceil().max(1.0) as u32);
    let mut pm = resvg::tiny_skia::Pixmap::new(pw, ph)?;
    let t = resvg::tiny_skia::Transform::from_scale(pw as f32 / size.width().max(1.0), ph as f32 / size.height().max(1.0));
    resvg::render(&tree, t, &mut pm.as_mut());
    // من alpha مضروب مسبقًا إلى مباشر
    let mut rgba = pm.take();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(DecodedImage { w: pw, h: ph, rgba, density: pw as f32 / w })
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(512)];
    let t = String::from_utf8_lossy(head);
    let t = t.trim_start_matches('\u{feff}').trim_start();
    t.starts_with("<svg") || (t.starts_with("<?xml") && String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).contains("<svg"))
}

pub fn decode_image(bytes: &[u8]) -> Option<DecodedImage> {
    if looks_like_svg(bytes) {
        return rasterize_svg(bytes, Some((300.0, 150.0)));
    }
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 || (w as u64) * (h as u64) > 40_000_000 {
        return None;
    }
    let img = if w > 2400 {
        img.resize(2400, (2400u64 * h as u64 / w as u64).max(1) as u32, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(DecodedImage { w: rgba.width(), h: rgba.height(), rgba: rgba.into_raw(), density: 1.0 })
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn load_image(key: &str) -> Option<Arc<DecodedImage>> {
    use base64::Engine;
    let bytes: Vec<u8> = if let Some(rest) = key.strip_prefix("data:") {
        let (meta, data) = rest.split_once(',')?;
        if meta.ends_with(";base64") {
            base64::engine::general_purpose::STANDARD.decode(data.trim().replace(char::is_whitespace, "")).ok()?
        } else {
            percent_decode(data)
        }
    } else if key.starts_with("file://") {
        std::fs::read(Url::parse(key).ok()?.to_file_path().ok()?).ok()?
    } else {
        let resp = client().get(key).send().ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let b = resp.bytes().ok()?;
        if b.len() > 8 * 1024 * 1024 {
            return None;
        }
        b.to_vec()
    };
    decode_image(&bytes).map(Arc::new)
}

pub fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("mailto:") || lower.starts_with("tel:") || lower.starts_with("data:") {
        return None;
    }
    if base.starts_with("about:") {
        return Url::parse(href).ok().map(|u| u.to_string());
    }
    Url::parse(base).ok()?.join(href).ok().map(|u| u.to_string())
}

/// يحوّل ما كتبه المستخدم في شريط العنوان إلى رابط كامل.
pub fn normalize_input(input: &str) -> String {
    let t = input.trim();
    if t.is_empty() {
        return "about:blank".into();
    }
    let lower = t.to_ascii_lowercase();
    for p in ["http://", "https://", "file://", "about:"] {
        if lower.starts_with(p) {
            return t.to_string();
        }
    }
    // مسار ملف محلي
    let looks_path = t.starts_with('/') || t.starts_with("./") || t.starts_with("../") || t.starts_with("~/")
        || (t.len() > 2 && t.as_bytes()[1] == b':' && (t.as_bytes()[2] == b'\\' || t.as_bytes()[2] == b'/'));
    if looks_path {
        if let Ok(abs) = std::fs::canonicalize(t) {
            if let Ok(u) = Url::from_file_path(&abs) {
                return u.to_string();
            }
        }
    }
    let host_part = t.split(['/', '?', '#']).next().unwrap_or(t);
    let is_localhost = host_part.starts_with("localhost") || host_part.starts_with("127.") || host_part.starts_with("[::1]");
    let has_dot = host_part.contains('.');
    let no_space = !t.contains(char::is_whitespace);
    if no_space && (has_dot || is_localhost) {
        let scheme = if is_localhost { "http" } else { "https" };
        let cand = format!("{scheme}://{t}");
        if Url::parse(&cand).is_ok() {
            return cand;
        }
    }
    search_url(t)
}

pub fn search_url(q: &str) -> String {
    let enc: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
    format!("https://html.duckduckgo.com/html/?q={enc}")
}

fn client() -> &'static reqwest::blocking::Client {
    static C: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    C.get_or_init(|| {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert(reqwest::header::ACCEPT, "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,image/png,image/svg+xml,*/*;q=0.8".parse().unwrap());
        h.insert(reqwest::header::ACCEPT_LANGUAGE, "ar,en-US;q=0.8,en;q=0.6".parse().unwrap());
        reqwest::blocking::Client::builder()
            .default_headers(h)
            .user_agent(UA)
            .cookie_store(true)
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .expect("إنشاء عميل HTTP")
    })
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn error_page(url: &str, msg: &str) -> String {
    format!(
        "<!DOCTYPE html><html lang=ar dir=rtl><head><meta charset=utf-8><title>تعذر فتح الصفحة</title>\
         <style>body{{font-family:sans-serif;background:#fff;color:#222;padding:60px 40px}} \
         h1{{color:#b3261e}} .u{{color:#555;direction:ltr;unicode-bidi:plaintext}} code{{background:#f1f1f1;padding:2px 6px}}</style></head>\
         <body><h1>تعذر فتح الصفحة</h1><p class=u>{}</p><p>{}</p>\
         <p>تحقق من العنوان أو من اتصال الإنترنت ثم حاول مرة أخرى (F5).</p></body></html>",
        esc(url),
        esc(msg)
    )
}

fn file_listing(path: &std::path::Path, url: &str) -> String {
    let mut rows = String::new();
    if let Ok(rd) = std::fs::read_dir(path) {
        let mut names: Vec<_> = rd.flatten().collect();
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let name = e.file_name().to_string_lossy().to_string();
            let is_dir = e.path().is_dir();
            let href = Url::from_file_path(e.path()).map(|u| u.to_string()).unwrap_or_default();
            rows.push_str(&format!(
                "<li><a href=\"{}\">{}{}</a></li>",
                esc(&href),
                esc(&name),
                if is_dir { "/" } else { "" }
            ));
        }
    }
    format!(
        "<!DOCTYPE html><html dir=ltr><head><meta charset=utf-8><title>{0}</title></head><body>\
         <h2>{0}</h2><ul>{1}</ul></body></html>",
        esc(url),
        rows
    )
}

fn fetch_text(url: &str, limit: usize) -> Result<(String, String, String), String> {
    fetch_text_req(url, limit, None)
}

fn fetch_text_req(url: &str, limit: usize, post_body: Option<&str>) -> Result<(String, String, String), String> {
    // يرجع (الرابط النهائي، نوع المحتوى، النص)
    let req = match post_body {
        Some(b) => client()
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(b.to_string()),
        None => client().get(url),
    };
    let resp = req.send().map_err(|e| describe_err(&e))?;
    let status = resp.status();
    let final_url = resp.url().to_string();
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if let Some(len) = resp.content_length() {
        if len as usize > limit * 4 && !ctype.starts_with("text/html") {
            return Err("الملف كبير جدًا".into());
        }
    }
    let bytes = resp.bytes().map_err(|e| describe_err(&e))?;
    if bytes.len() > limit {
        return Err("الصفحة كبيرة جدًا".into());
    }
    let mut text = decode_bytes(&bytes, &ctype, ctype.is_empty() || ctype.contains("html"));
    if !status.is_success() && text.trim().is_empty() {
        text = error_page(&final_url, &format!("رد الخادم بالحالة {status}"));
    }
    Ok((final_url, ctype, text))
}

/// يفكّ البايتات حسب charset الترويسة، ثم BOM، ثم وسم meta، وإلا UTF-8.
pub fn decode_bytes(bytes: &[u8], ctype: &str, sniff_meta: bool) -> String {
    let find_label = |s: &str| -> Option<&'static encoding_rs::Encoding> {
        let i = s.find("charset=")?;
        let v = s[i + 8..].trim_start_matches(|c| c == '"' || c == '\'' || c == ' ');
        let end = v.find(|c: char| c == '"' || c == '\'' || c == ';' || c == ' ' || c == '>' || c == '/').unwrap_or(v.len());
        encoding_rs::Encoding::for_label(v[..end].as_bytes())
    };
    if let Some((enc, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return enc.decode(bytes).0.into_owned();
    }
    let mut enc = find_label(ctype);
    if enc.is_none() && sniff_meta {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
        enc = find_label(&head);
    }
    match enc {
        Some(e) if e != encoding_rs::UTF_8 => e.decode(bytes).0.into_owned(),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
        },
    }
}

fn describe_err(e: &reqwest::Error) -> String {
    let mut s = e.to_string();
    let mut src = std::error::Error::source(e);
    while let Some(inner) = src {
        s.push_str(": ");
        s.push_str(&inner.to_string());
        src = inner.source();
    }
    s
}

/// يحوّل url(...) النسبية داخل CSS إلى روابط مطلقة نسبةً إلى رابط الملف.
pub fn absolutize_css_urls(css: &str, base: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("url(") {
        out.push_str(&rest[..i + 4]);
        let after = &rest[i + 4..];
        match after.find(')') {
            Some(end) => {
                let raw = after[..end].trim();
                let u = raw.trim_matches(|c| c == '"' || c == '\'');
                if u.starts_with("data:") || u.starts_with("http://") || u.starts_with("https://") || u.starts_with('#') || u.is_empty() {
                    out.push_str(raw);
                } else if let Some(abs) = resolve(base, u) {
                    out.push('"');
                    out.push_str(&abs);
                    out.push('"');
                } else {
                    out.push_str(raw);
                }
                out.push(')');
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(after);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// روابط الصور داخل CSS (خلفيات) بعد التحويل إلى مطلقة.
pub fn css_image_urls(css: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = css;
    while let Some(i) = rest.find("url(") {
        let after = &rest[i + 4..];
        let Some(end) = after.find(')') else { break };
        let u = after[..end].trim().trim_matches(|c| c == '"' || c == '\'');
        let l = u.to_ascii_lowercase();
        let path = l.split(['?', '#']).next().unwrap_or("");
        let is_img = l.starts_with("data:image/") || [".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg"].iter().any(|e| path.ends_with(e));
        if is_img && (l.starts_with("http") || l.starts_with("data:") || l.starts_with("file:")) && !out.contains(&u.to_string()) {
            out.push(u.to_string());
        }
        rest = &after[end + 1..];
    }
    out
}

fn fix_imports(css: String, sheet_url: &str, depth: u32) -> String {
    if depth > 2 || !css.contains("@import") {
        return css;
    }
    let mut prefix = String::new();
    let mut rest = String::new();
    for stmt in css.split_inclusive(';') {
        let t = stmt.trim_start();
        if t.starts_with("@import") {
            let body = &t[7..];
            let target = if let Some(i) = body.find("url(") {
                let r = &body[i + 4..];
                r.find(')').map(|e| r[..e].trim().trim_matches(|c| c == '"' || c == '\'').to_string())
            } else {
                let q = body.find(['"', '\'']);
                q.and_then(|i| {
                    let qc = body.as_bytes()[i] as char;
                    body[i + 1..].find(qc).map(|e| body[i + 1..i + 1 + e].to_string())
                })
            };
            if let Some(t) = target.and_then(|t| resolve(sheet_url, &t)) {
                if t.starts_with("http") && !t.contains("fonts.googleapis.com") {
                    if let Ok((u, _, text)) = fetch_text(&t, 2 * 1024 * 1024) {
                        prefix.push_str(&fix_imports(text, &u, depth + 1));
                        prefix.push('\n');
                    }
                }
            }
        } else {
            rest.push_str(stmt);
        }
    }
    prefix + &rest
}

pub fn stylesheet_links(dom: &markup5ever_rcdom::RcDom, base: &str) -> Vec<String> {
    let mut out = Vec::new();
    dom::walk(&dom.document, &mut |n| {
        if dom::tag(n) == Some("link") {
            let rel = dom::attr(n, "rel").unwrap_or_default().to_ascii_lowercase();
            if rel.split_whitespace().any(|r| r == "stylesheet") {
                let media = dom::attr(n, "media").unwrap_or_default().to_ascii_lowercase();
                if media.contains("print") && !media.contains("screen") {
                    return;
                }
                if let Some(h) = dom::attr(n, "href") {
                    if let Some(u) = resolve(base, &h) {
                        if u.starts_with("http") || u.starts_with("file:") {
                            out.push(u);
                        }
                    }
                }
            }
        }
    });
    out.truncate(14);
    out
}

fn load_sheet(url: &str) -> Option<String> {
    if let Some(path) = url.strip_prefix("file://") {
        let p = Url::parse(url).ok()?.to_file_path().ok().unwrap_or_else(|| path.into());
        let css = std::fs::read(p).ok().map(|b| decode_bytes(&b, "", false))?;
        return Some(absolutize_css_urls(&fix_imports(css, url, 0), url));
    }
    let (final_url, ctype, text) = fetch_text(url, 3 * 1024 * 1024).ok()?;
    if ctype.starts_with("text/html") {
        return None;
    }
    Some(absolutize_css_urls(&fix_imports(text, &final_url, 0), &final_url))
}

/// يحوّل WOFF (النسخة 1) إلى sfnt (TTF/OTF) قابل للتحميل.
pub fn woff1_to_sfnt(d: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    if d.len() < 44 || &d[0..4] != b"wOFF" {
        return None;
    }
    let be16 = |o: usize| u16::from_be_bytes([d[o], d[o + 1]]) as usize;
    let be32 = |o: usize| u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]) as usize;
    let flavor = &d[4..8];
    let n = be16(12);
    let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for i in 0..n {
        let o = 44 + i * 20;
        if o + 20 > d.len() {
            return None;
        }
        let tag = [d[o], d[o + 1], d[o + 2], d[o + 3]];
        let (off, clen, olen) = (be32(o + 4), be32(o + 8), be32(o + 12));
        if off + clen > d.len() || olen > 32 * 1024 * 1024 {
            return None;
        }
        let raw = &d[off..off + clen];
        let data = if clen < olen {
            let mut out = Vec::with_capacity(olen);
            flate2::read::ZlibDecoder::new(raw).read_to_end(&mut out).ok()?;
            out
        } else {
            raw.to_vec()
        };
        tables.push((tag, data));
    }
    tables.sort_by_key(|t| t.0);
    let mut out = Vec::new();
    out.extend_from_slice(flavor);
    out.extend_from_slice(&(n as u16).to_be_bytes());
    let mut sr = 1usize;
    let mut es = 0u16;
    while sr * 2 <= n {
        sr *= 2;
        es += 1;
    }
    out.extend_from_slice(&((sr * 16) as u16).to_be_bytes());
    out.extend_from_slice(&es.to_be_bytes());
    out.extend_from_slice(&((n * 16 - sr * 16) as u16).to_be_bytes());
    let mut offset = 12 + n * 16;
    let mut dir = Vec::new();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        let mut sum: u32 = 0;
        for c in data.chunks(4) {
            let mut b = [0u8; 4];
            b[..c.len()].copy_from_slice(c);
            sum = sum.wrapping_add(u32::from_be_bytes(b));
        }
        dir.extend_from_slice(tag);
        dir.extend_from_slice(&sum.to_be_bytes());
        dir.extend_from_slice(&(offset as u32).to_be_bytes());
        dir.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 12 + n * 16 + body.len();
    }
    out.extend_from_slice(&dir);
    out.extend_from_slice(&body);
    Some(out)
}

fn load_font(url: &str, fmt: &str) -> Option<Vec<u8>> {
    let l = url.to_ascii_lowercase();
    let path = l.split(['?', '#']).next().unwrap_or("");
    let is_woff2 = fmt.contains("woff2") || path.ends_with(".woff2");
    if is_woff2 {
        return None;
    }
    let bytes: Vec<u8> = if let Some(rest) = url.strip_prefix("data:") {
        use base64::Engine;
        let (meta, data) = rest.split_once(',')?;
        if !meta.ends_with(";base64") {
            return None;
        }
        base64::engine::general_purpose::STANDARD.decode(data.trim().replace(char::is_whitespace, "")).ok()?
    } else if url.starts_with("file://") {
        std::fs::read(Url::parse(url).ok()?.to_file_path().ok()?).ok()?
    } else {
        let resp = client().get(url).send().ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let b = resp.bytes().ok()?;
        if b.len() > 6 * 1024 * 1024 {
            return None;
        }
        b.to_vec()
    };
    if bytes.starts_with(b"wOFF") {
        return woff1_to_sfnt(&bytes);
    }
    if bytes.starts_with(&[0, 1, 0, 0]) || bytes.starts_with(b"OTTO") || bytes.starts_with(b"true") || bytes.starts_with(b"ttcf") {
        return Some(bytes);
    }
    None
}

fn load_script(url: &str) -> Option<String> {
    if url.starts_with("file://") {
        return std::fs::read_to_string(Url::parse(url).ok()?.to_file_path().ok()?).ok();
    }
    let (_, ctype, text) = fetch_text(url, 2 * 1024 * 1024).ok()?;
    if ctype.starts_with("text/html") {
        return None;
    }
    Some(text)
}

pub fn fetch_page(url: &str) -> Result<Fetched, String> {
    fetch_page_req(url, None)
}

/// جلب صفحة؛ إن مُرّر `post_body` يُرسل كطلب POST (application/x-www-form-urlencoded).
pub fn fetch_page_req(url: &str, post_body: Option<&str>) -> Result<Fetched, String> {
    let (final_url, html) = if url == "about:home" {
        (url.to_string(), HOME_HTML.to_string())
    } else if url == "about:blank" {
        (url.to_string(), String::new())
    } else if url.starts_with("about:") {
        return Err("صفحة about غير معروفة".into());
    } else if url.starts_with("file://") {
        let path = Url::parse(url)
            .map_err(|e| e.to_string())?
            .to_file_path()
            .map_err(|_| "مسار ملف غير صالح".to_string())?;
        if path.is_dir() {
            (url.to_string(), file_listing(&path, url))
        } else {
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            let text = decode_bytes(&bytes, "", true);
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext == "html" || ext == "htm" || ext == "xhtml" {
                (url.to_string(), text)
            } else {
                (url.to_string(), format!("<pre>{}</pre>", esc(&text)))
            }
        }
    } else if url.starts_with("http://") || url.starts_with("https://") {
        let (final_url, ctype, text) = fetch_text_req(url, MAX_BODY, post_body)?;
        if ctype.starts_with("text/html") || ctype.contains("xhtml") || ctype.is_empty() {
            (final_url, text)
        } else if ctype.starts_with("text/") || ctype.contains("json") || ctype.contains("xml") || ctype.contains("javascript") {
            (final_url, format!("<pre>{}</pre>", esc(&text)))
        } else if ctype.starts_with("image/") {
            (
                final_url.clone(),
                format!("<img src=\"{}\">", esc(&final_url)),
            )
        } else {
            (
                final_url.clone(),
                format!("<p>نوع الملف ({}) غير مدعوم، والتنزيل سيُضاف لاحقًا.</p>", esc(&ctype)),
            )
        }
    } else {
        return Err("نوع الرابط غير مدعوم".into());
    };

    let dom = dom::parse(&html);
    let base = dom::base_url(&dom, &final_url);
    let links = stylesheet_links(&dom, &base);
    let mut img_keys: Vec<String> = Vec::new();
    dom::walk(&dom.document, &mut |n| {
        if dom::tag(n) == Some("img") && img_keys.len() < 48 {
            if let Some(k) = dom::image_src(n).and_then(|s| image_key(&base, &s)) {
                if !img_keys.contains(&k) {
                    img_keys.push(k);
                }
            }
        }
    });
    let mut inline_css: Vec<String> = Vec::new();
    dom::walk(&dom.document, &mut |n| {
        if dom::tag(n) == Some("style") {
            inline_css.push(absolutize_css_urls(&dom::text_content(n), &base));
        } else if let Some(st) = dom::attr(n, "style") {
            if st.contains("url(") {
                inline_css.push(absolutize_css_urls(&st, &base));
            }
        }
    });
    let mut script_urls: Vec<String> = Vec::new();
    dom::walk(&dom.document, &mut |n| {
        if dom::tag(n) == Some("script") && is_classic_script(n) && script_urls.len() < 24 {
            if let Some(u) = dom::attr(n, "src").and_then(|h| resolve(&base, &h)) {
                if (u.starts_with("http") || u.starts_with("file:")) && !script_urls.contains(&u) {
                    script_urls.push(u);
                }
            }
        }
    });
    drop(dom);
    let mut sheets = HashMap::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = links.iter().map(|u| (u.clone(), s.spawn(move || load_sheet(u)))).collect();
        for (u, h) in handles {
            if let Ok(Some(css)) = h.join() {
                sheets.insert(u, css);
            }
        }
    });
    for css in sheets.values().chain(inline_css.iter()) {
        for u in css_image_urls(css) {
            if img_keys.len() < 72 && !img_keys.contains(&u) {
                img_keys.push(u);
            }
        }
    }
    let mut images = HashMap::new();
    for chunk in img_keys.chunks(8) {
        std::thread::scope(|s| {
            let handles: Vec<_> = chunk.iter().map(|k| (k.clone(), s.spawn(move || load_image(k)))).collect();
            for (k, h) in handles {
                if let Ok(Some(img)) = h.join() {
                    images.insert(k, img);
                }
            }
        });
    }
    // خطوط الويب (@font-face): نفضّل TTF/OTF ثم WOFF (WOFF2 غير مدعوم)
    let mut face_jobs: Vec<(String, String, String)> = Vec::new();
    for css in sheets.values().chain(inline_css.iter()) {
        for (fam, srcs) in crate::css::font_faces(css) {
            let pick = srcs
                .iter()
                .find(|(u, f)| f.contains("truetype") || f.contains("opentype") || u.to_ascii_lowercase().split(['?', '#']).next().is_some_and(|p| p.ends_with(".ttf") || p.ends_with(".otf")))
                .or_else(|| srcs.iter().find(|(u, f)| f == "woff" || u.to_ascii_lowercase().split(['?', '#']).next().is_some_and(|p| p.ends_with(".woff"))));
            if let Some((u, f)) = pick {
                if face_jobs.len() < 10 && !face_jobs.iter().any(|j| j.1 == *u) {
                    face_jobs.push((fam.clone(), u.clone(), f.clone()));
                }
            }
        }
    }
    let mut fonts: Vec<Arc<FontData>> = Vec::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = face_jobs.iter().map(|(fam, u, f)| (fam.clone(), s.spawn(move || load_font(u, f)))).collect();
        for (fam, h) in handles {
            if let Ok(Some(data)) = h.join() {
                fonts.push(Arc::new(FontData { css_name: fam, data }));
            }
        }
    });
    let mut scripts = HashMap::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = script_urls.iter().map(|u| (u.clone(), s.spawn(move || load_script(u)))).collect();
        for (u, h) in handles {
            if let Ok(Some(code)) = h.join() {
                scripts.insert(u, code);
            }
        }
    });
    Ok(Fetched { url: final_url, html, sheets, images, scripts, fonts })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_normalization() {
        assert_eq!(normalize_input("https://a.com/x"), "https://a.com/x");
        assert_eq!(normalize_input("example.com"), "https://example.com");
        assert_eq!(normalize_input("localhost:8080/x"), "http://localhost:8080/x");
        assert!(normalize_input("rust language").starts_with("https://html.duckduckgo.com/html/?q=rust+language"));
        assert!(normalize_input("كيف أتعلم راست").contains("duckduckgo"));
        assert_eq!(normalize_input("  "), "about:blank");
        assert_eq!(normalize_input("about:home"), "about:home");
    }

    #[test]
    fn resolve_urls() {
        assert_eq!(resolve("https://a.com/x/y.html", "z.css").as_deref(), Some("https://a.com/x/z.css"));
        assert_eq!(resolve("https://a.com/x/", "/r").as_deref(), Some("https://a.com/r"));
        assert_eq!(resolve("https://a.com/", "//b.com/p").as_deref(), Some("https://b.com/p"));
        assert!(resolve("https://a.com/", "javascript:void(0)").is_none());
        assert!(resolve("https://a.com/", "mailto:a@b.c").is_none());
    }

    #[test]
    fn about_pages() {
        let f = fetch_page("about:home").unwrap();
        assert!(f.html.contains("متصفح Rust"));
        assert!(fetch_page("about:blank").unwrap().html.is_empty());
    }
}


// ───────────────────────── طلبات JavaScript (fetch / XHR) ─────────────────────────

pub struct JsRequest {
    pub id: u32,
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub page_url: String,
}

pub struct JsResponse {
    pub id: u32,
    pub status: u16,
    pub status_text: String,
    pub headers: String,
    pub body: String,
    pub url: String,
    pub error: Option<String>,
}

fn anon_client() -> &'static reqwest::blocking::Client {
    static C: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .expect("إنشاء عميل HTTP")
    })
}

/// ينفّذ طلب fetch/XHR مع سياسة نفس الأصل (SOP) وفحص CORS الأساسي.
pub fn js_request(req: &JsRequest) -> JsResponse {
    let fail = |e: &str| JsResponse { id: req.id, status: 0, status_text: String::new(), headers: String::new(), body: String::new(), url: req.url.clone(), error: Some(e.to_string()) };
    let Ok(target) = Url::parse(&req.url) else { return fail("رابط غير صالح") };
    if !matches!(target.scheme(), "http" | "https") {
        return fail("نوع الرابط غير مدعوم");
    }
    let page = Url::parse(&req.page_url).ok();
    let page_origin = page.as_ref().map(|p| p.origin().ascii_serialization()).unwrap_or_default();
    let same = page.as_ref().is_some_and(|p| p.origin() == target.origin());
    if !same && page.as_ref().map_or(true, |p| !matches!(p.scheme(), "http" | "https")) {
        return fail("محظور: صفحة محلية لا تطلب من الإنترنت");
    }
    let method = reqwest::Method::from_bytes(req.method.to_ascii_uppercase().as_bytes()).unwrap_or(reqwest::Method::GET);
    let simple_method = matches!(method, reqwest::Method::GET | reqwest::Method::HEAD | reqwest::Method::POST);
    let simple_headers = req.headers.iter().all(|(k, _)| matches!(k.to_ascii_lowercase().as_str(), "accept" | "accept-language" | "content-language" | "content-type"));
    if !same && !(simple_method && simple_headers) {
        return fail("CORS: طلبات preflight غير مدعومة");
    }
    let c = if same { client() } else { anon_client() };
    let mut rb = c.request(method, target);
    for (k, v) in &req.headers {
        let lk = k.to_ascii_lowercase();
        if matches!(lk.as_str(), "cookie" | "host" | "origin" | "referer" | "user-agent" | "content-length" | "connection") {
            continue;
        }
        rb = rb.header(k.as_str(), v.as_str());
    }
    if !same {
        rb = rb.header("Origin", page_origin.as_str());
    }
    if let Some(b) = &req.body {
        if !req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
            rb = rb.header("Content-Type", "text/plain;charset=UTF-8");
        }
        rb = rb.body(b.clone());
    }
    let resp = match rb.send() {
        Ok(r) => r,
        Err(e) => return fail(&describe_err(&e)),
    };
    if !same {
        let acao = resp.headers().get("access-control-allow-origin").and_then(|v| v.to_str().ok()).unwrap_or("");
        if acao != "*" && acao != page_origin {
            return fail("CORS: الخادم لم يسمح بهذا الأصل");
        }
    }
    let status = resp.status();
    let final_url = resp.url().to_string();
    let mut hdrs = String::new();
    for (k, v) in resp.headers() {
        if let Ok(v) = v.to_str() {
            hdrs.push_str(&format!("{}: {}\n", k.as_str(), v));
        }
    }
    let ctype = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let bytes = match resp.bytes() {
        Ok(b) if b.len() <= 8 * 1024 * 1024 => b,
        Ok(_) => return fail("الاستجابة كبيرة جدًا"),
        Err(e) => return fail(&describe_err(&e)),
    };
    JsResponse {
        id: req.id,
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or("").to_string(),
        headers: hdrs,
        body: decode_bytes(&bytes, &ctype, false),
        url: final_url,
        error: None,
    }
}
