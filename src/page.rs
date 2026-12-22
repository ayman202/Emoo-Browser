//! الصفحة الحيّة: شجرة DOM + بيئة JavaScript، وبناء التخطيط منها.

use crate::dom;
use crate::js::JsRuntime;
use crate::layout::{layout_document, Layout};
use crate::net::{self, DecodedImage, FontData, Fetched};
use crate::style::Cascade;
use cosmic_text::FontSystem;
use markup5ever_rcdom::RcDom;
use std::collections::HashMap;
use std::sync::Arc;

pub struct Page {
    pub dom: RcDom,
    pub base: String,
    link_sheets: HashMap<String, String>,
    images: HashMap<String, Arc<DecodedImage>>,
    pub js: Option<JsRuntime>,
    fonts: Vec<Arc<FontData>>,
    font_map: std::cell::RefCell<Option<HashMap<String, String>>>,
}

impl Page {
    /// يحلّل المستند، وينفّذ سكربتاته (إن كان JS مفعّلًا)، ويطلق DOMContentLoaded/load.
    pub fn load(f: &Fetched, viewport: (f32, f32), dpr: f32, js_enabled: bool) -> Page {
        let dom = dom::parse(&f.html);
        let base = dom::base_url(&dom, &f.url);
        let mut page = Page {
            dom,
            base,
            link_sheets: f.sheets.clone(),
            images: f.images.clone(),
            js: None,
            fonts: f.fonts.clone(),
            font_map: std::cell::RefCell::new(None),
        };
        if js_enabled {
            page.run_scripts(f, viewport, dpr);
        }
        page
    }

    fn run_scripts(&mut self, f: &Fetched, viewport: (f32, f32), dpr: f32) {
        let mut scripts: Vec<(String, String)> = Vec::new();
        dom::walk(&self.dom.document, &mut |n| {
            if dom::tag(n) == Some("script") && net::is_classic_script(n) {
                match dom::attr(n, "src") {
                    Some(src) => {
                        if let Some(u) = net::resolve(&self.base, &src) {
                            if let Some(code) = f.scripts.get(&u) {
                                scripts.push((u, code.clone()));
                            }
                        }
                    }
                    None => {
                        let code = dom::text_content(n);
                        if !code.trim().is_empty() {
                            scripts.push(("inline".into(), code));
                        }
                    }
                }
            }
        });
        let Some(mut rt) = JsRuntime::new(&self.dom.document, &f.url, viewport, dpr) else { return };
        for (label, code) in &scripts {
            if code.len() > 2_000_000 {
                eprintln!("[js] تخطي سكربت كبير: {label}");
                continue;
            }
            rt.run_script(code, label);
        }
        rt.set_ready("interactive");
        rt.fire("document", "DOMContentLoaded");
        rt.set_ready("complete");
        rt.fire("window", "load");
        self.js = Some(rt);
    }

    fn collect_sheets(&self) -> Vec<String> {
        let mut sheets: Vec<String> = Vec::new();
        dom::walk(&self.dom.document, &mut |n| match dom::tag(n) {
            Some("style") => {
                let media = dom::attr(n, "media").unwrap_or_default().to_ascii_lowercase();
                if !(media.contains("print") && !media.contains("screen")) {
                    sheets.push(net::absolutize_css_urls(&dom::text_content(n), &self.base));
                }
            }
            Some("link") => {
                let rel = dom::attr(n, "rel").unwrap_or_default().to_ascii_lowercase();
                if rel.split_whitespace().any(|r| r == "stylesheet") {
                    if let Some(u) = dom::attr(n, "href").and_then(|h| net::resolve(&self.base, &h)) {
                        if let Some(css) = self.link_sheets.get(&u) {
                            sheets.push(css.clone());
                        }
                    }
                }
            }
            _ => {}
        });
        sheets
    }

    /// يحمّل خطوط الصفحة في FontSystem (مرة واحدة) ويرجع خريطة اسم CSS ← اسم الخط الداخلي.
    fn font_map(&self, fs: &mut FontSystem) -> HashMap<String, String> {
        if let Some(m) = self.font_map.borrow().as_ref() {
            return m.clone();
        }
        let mut map = HashMap::new();
        for f in &self.fonts {
            let before: std::collections::HashSet<_> = fs.db().faces().map(|i| i.id).collect();
            fs.db_mut().load_font_data(f.data.clone());
            let internal = fs.db().faces().find(|i| !before.contains(&i.id)).and_then(|i| i.families.first().map(|(n, _)| n.clone()));
            if let Some(n) = internal {
                map.insert(f.css_name.to_ascii_lowercase(), n);
            }
        }
        *self.font_map.borrow_mut() = Some(map.clone());
        map
    }

    pub fn layout(&self, fs: &mut FontSystem, width: f32, height: f32, scale: f32) -> Layout {
        let sheets = self.collect_sheets();
        let fonts = self.font_map(fs);
        let cascade = Cascade::new(&sheets, width / scale, height / scale).with_base(&self.base).with_fonts(fonts);
        layout_document(fs, &self.dom, &cascade, &self.base, width, height, scale, &self.images)
    }
}

/// اختصار للاستخدام في الاختبارات ولقطات الشاشة بدون JS.
#[allow(dead_code)]
pub fn build(fs: &mut FontSystem, f: &Fetched, width: f32, height: f32, scale: f32) -> Layout {
    Page::load(f, (width / scale, height / scale), scale, false).layout(fs, width, height, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &str) -> Page {
        Page::load(&Fetched::simple("https://t.test/", html.into()), (800.0, 600.0), 1.0, true)
    }

    fn text_of(p: &Page, id: &str) -> String {
        let mut out = String::new();
        dom::walk(&p.dom.document, &mut |n| {
            if dom::attr(n, "id").as_deref() == Some(id) {
                out = dom::text_content(n);
            }
        });
        out
    }

    #[test]
    fn scripts_mutate_the_dom() {
        let p = page("<body><p id=a>old</p><ul id=l></ul><script>document.getElementById('a').textContent='new';\
                      const li=document.createElement('li');li.textContent='x';document.getElementById('l').appendChild(li);</script></body>");
        assert_eq!(text_of(&p, "a"), "new");
        assert_eq!(text_of(&p, "l"), "x");
    }

    #[test]
    fn errors_do_not_stop_later_scripts() {
        let p = page("<body><p id=a>0</p><script>throw 1</script><script>document.getElementById('a').textContent='ran'</script></body>");
        assert_eq!(text_of(&p, "a"), "ran");
    }

    #[test]
    fn timers_run_on_tick() {
        let mut p = page("<body><p id=a>0</p><script>setTimeout(()=>{document.getElementById('a').textContent='t'},0)</script></body>");
        std::thread::sleep(std::time::Duration::from_millis(5));
        p.js.as_mut().unwrap().tick();
        assert_eq!(text_of(&p, "a"), "t");
        assert!(p.js.as_mut().unwrap().take_dirty());
    }

    #[test]
    fn click_dispatch_bubbles_and_can_prevent_default() {
        let mut p = page("<body><div id=o><button id=b>go</button></div><script>\
            document.getElementById('o').addEventListener('click',e=>{e.preventDefault();document.getElementById('o').setAttribute('data-hit',e.target.id)});</script></body>");
        let mut btn = None;
        dom::walk(&p.dom.document, &mut |n| {
            if dom::attr(n, "id").as_deref() == Some("b") {
                btn = Some(n.clone());
            }
        });
        let allowed = p.js.as_mut().unwrap().click(&btn.unwrap(), 1.0, 1.0);
        assert!(!allowed, "preventDefault يجب أن يمنع السلوك الافتراضي");
        let mut hit = String::new();
        dom::walk(&p.dom.document, &mut |n| {
            if let Some(v) = dom::attr(n, "data-hit") {
                hit = v;
            }
        });
        assert_eq!(hit, "b");
    }

    #[test]
    fn selectors_innerhtml_and_location() {
        let mut p = page("<body><div id=d class='x y'><span>1</span><span>2</span></div><script>\
            const d=document.querySelector('.x.y');\
            d.innerHTML='<b>'+d.querySelectorAll('span').length+'</b>';\
            document.title='T';\
            if(location.hostname==='t.test') d.setAttribute('data-ok','1');\
            setTimeout(()=>location.href='/next',0);</script></body>");
        assert_eq!(text_of(&p, "d"), "2");
        let rt = p.js.as_mut().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        rt.tick();
        assert_eq!(rt.take_nav().as_deref(), Some("https://t.test/next"));
        let mut ok = false;
        dom::walk(&p.dom.document, &mut |n| ok |= dom::attr(n, "data-ok").is_some());
        assert!(ok);
    }

    #[test]
    fn js_changes_reach_the_layout() {
        let mut fs = FontSystem::new();
        let p = page("<body><p id=a>old</p><script>document.getElementById('a').style.display='none'</script></body>");
        let l = p.layout(&mut fs, 600.0, 400.0, 1.0);
        assert!(l.items.is_empty(), "display:none عبر JS يجب أن يخفي العنصر");
    }
}
