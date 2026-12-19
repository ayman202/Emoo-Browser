//! الشبكة: جلب الصفحات وملفات CSS، وتحويل نص شريط العنوان إلى رابط.

use crate::dom;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use url::Url;

pub const UA: &str = "Mozilla/5.0 (compatible; RustBrowser/0.2; +https://github.com/)";
const HOME_HTML: &str = include_str!("home.html");
const MAX_BODY: usize = 12 * 1024 * 1024;

pub struct DecodedImage {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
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
}

impl Fetched {
    pub fn simple(url: &str, html: String) -> Fetched {
        Fetched { url: url.to_string(), html, sheets: HashMap::new(), images: HashMap::new(), scripts: HashMap::new() }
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

pub fn decode_image(bytes: &[u8]) -> Option<DecodedImage> {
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
    Some(DecodedImage { w: rgba.width(), h: rgba.height(), rgba: rgba.into_raw() })
}

fn load_image(key: &str) -> Option<Arc<DecodedImage>> {
    use base64::Engine;
    let bytes: Vec<u8> = if let Some(rest) = key.strip_prefix("data:") {
        let (meta, data) = rest.split_once(',')?;
        if meta.ends_with(";base64") {
            base64::engine::general_purpose::STANDARD.decode(data.trim().replace(char::is_whitespace, "")).ok()?
        } else {
            return None;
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
        reqwest::blocking::Client::builder()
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
    // يرجع (الرابط النهائي، نوع المحتوى، النص)
    let resp = client().get(url).send().map_err(|e| describe_err(&e))?;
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
    let mut text = String::from_utf8_lossy(&bytes).to_string();
    if !status.is_success() && text.trim().is_empty() {
        text = error_page(&final_url, &format!("رد الخادم بالحالة {status}"));
    }
    Ok((final_url, ctype, text))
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
        return std::fs::read_to_string(p).ok();
    }
    let (final_url, ctype, text) = fetch_text(url, 3 * 1024 * 1024).ok()?;
    if ctype.starts_with("text/html") {
        return None;
    }
    Some(fix_imports(text, &final_url, 0))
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
            let text = String::from_utf8_lossy(&bytes).to_string();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext == "html" || ext == "htm" || ext == "xhtml" {
                (url.to_string(), text)
            } else {
                (url.to_string(), format!("<pre>{}</pre>", esc(&text)))
            }
        }
    } else if url.starts_with("http://") || url.starts_with("https://") {
        let (final_url, ctype, text) = fetch_text(url, MAX_BODY)?;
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
    let mut scripts = HashMap::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = script_urls.iter().map(|u| (u.clone(), s.spawn(move || load_script(u)))).collect();
        for (u, h) in handles {
            if let Ok(Some(code)) = h.join() {
                scripts.insert(u, code);
            }
        }
    });
    Ok(Fetched { url: final_url, html, sheets, images, scripts })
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
