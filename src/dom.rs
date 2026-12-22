//! أدوات مساعدة فوق شجرة DOM الناتجة من html5ever.

use html5ever::parse_document;
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

pub type Node = Handle;

pub fn parse(html: &str) -> RcDom {
    parse_document(RcDom::default(), Default::default())
        .from_utf8()
        .read_from(&mut html.as_bytes())
        .expect("قراءة HTML من الذاكرة لا تفشل")
}

pub fn tag(n: &Node) -> Option<&str> {
    match &n.data {
        NodeData::Element { name, .. } => Some(&*name.local),
        _ => None,
    }
}

pub fn attr(n: &Node, key: &str) -> Option<String> {
    if let NodeData::Element { attrs, .. } = &n.data {
        for a in attrs.borrow().iter() {
            if &*a.name.local == key {
                return Some(a.value.to_string());
            }
        }
    }
    None
}

pub fn parent(n: &Node) -> Option<Node> {
    let w = n.parent.take();
    let r = w.as_ref().and_then(|w| w.upgrade());
    n.parent.set(w);
    r
}

pub fn children(n: &Node) -> Vec<Node> {
    n.children.borrow().clone()
}

pub fn is_element(n: &Node) -> bool {
    matches!(n.data, NodeData::Element { .. })
}

/// العنصر الشقيق السابق (عناصر فقط).
pub fn prev_element_sibling(n: &Node) -> Option<Node> {
    let p = parent(n)?;
    let kids = p.children.borrow();
    let mut prev: Option<Node> = None;
    for k in kids.iter() {
        if std::rc::Rc::ptr_eq(k, n) {
            return prev;
        }
        if is_element(k) {
            prev = Some(k.clone());
        }
    }
    None
}

pub fn element_index(n: &Node) -> (usize, usize) {
    // (الترتيب بين العناصر ابتداءً من 0، عدد العناصر)
    if let Some(p) = parent(n) {
        let kids = p.children.borrow();
        let mut idx = 0;
        let mut total = 0;
        for k in kids.iter() {
            if is_element(k) {
                if std::rc::Rc::ptr_eq(k, n) {
                    idx = total;
                }
                total += 1;
            }
        }
        return (idx, total);
    }
    (0, 1)
}

/// الترتيب بين العناصر من نفس الوسم (يبدأ من 0) وعددها.
pub fn element_index_of_type(n: &Node) -> (usize, usize) {
    let t = tag(n).map(String::from);
    if let Some(p) = parent(n) {
        let kids = p.children.borrow();
        let (mut idx, mut total) = (0, 0);
        for k in kids.iter() {
            if is_element(k) && tag(k).map(String::from) == t {
                if std::rc::Rc::ptr_eq(k, n) {
                    idx = total;
                }
                total += 1;
            }
        }
        return (idx, total);
    }
    (0, 1)
}

/// هل للعنصر أي أبناء (عناصر أو نص غير فارغ)؟
pub fn is_empty_element(n: &Node) -> bool {
    n.children.borrow().iter().all(|c| match &c.data {
        NodeData::Text { contents } => contents.borrow().is_empty(),
        NodeData::Comment { .. } => true,
        _ => false,
    })
}

/// عقدة اصطناعية (لـ ::before/::after من نوع block).
pub fn synthetic(text: &str) -> Node {
    use html5ever::tendril::StrTendril;
    use html5ever::{local_name, ns, QualName};
    let el = markup5ever_rcdom::Node::new(NodeData::Element {
        name: QualName::new(None, ns!(html), local_name!("span")),
        attrs: std::cell::RefCell::new(Vec::new()),
        template_contents: std::cell::RefCell::new(None),
        mathml_annotation_xml_integration_point: false,
    });
    if !text.is_empty() {
        let t = markup5ever_rcdom::Node::new(NodeData::Text { contents: std::cell::RefCell::new(StrTendril::from_slice(text)) });
        t.parent.set(Some(std::rc::Rc::downgrade(&el)));
        el.children.borrow_mut().push(t);
    }
    el
}

pub fn text_content(n: &Node) -> String {
    let mut s = String::new();
    fn go(n: &Node, s: &mut String) {
        match &n.data {
            NodeData::Text { contents } => s.push_str(&contents.borrow()),
            _ => {
                for c in n.children.borrow().iter() {
                    go(c, s);
                }
            }
        }
    }
    go(n, &mut s);
    s
}

pub fn find_first(n: &Node, name: &str) -> Option<Node> {
    if tag(n) == Some(name) {
        return Some(n.clone());
    }
    for c in n.children.borrow().iter() {
        if let Some(f) = find_first(c, name) {
            return Some(f);
        }
    }
    None
}

pub fn walk(n: &Node, f: &mut dyn FnMut(&Node)) {
    f(n);
    for c in n.children.borrow().iter() {
        walk(c, f);
    }
}

pub fn page_title(dom: &RcDom) -> Option<String> {
    let t = find_first(&dom.document, "title")?;
    let s = text_content(&t);
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() { None } else { Some(s) }
}

/// الرابط الأساسي للصفحة: يحترم وسم <base href>.
pub fn base_url(dom: &RcDom, doc_url: &str) -> String {
    if let Some(b) = find_first(&dom.document, "base") {
        if let Some(h) = attr(&b, "href") {
            if let Some(u) = crate::net::resolve(doc_url, &h) {
                return u;
            }
        }
    }
    doc_url.to_string()
}

fn pick_srcset(ss: &str) -> Option<String> {
    let mut best: Option<(f32, String)> = None;
    for cand in ss.split(',') {
        let mut it = cand.split_whitespace();
        let Some(url) = it.next() else { continue };
        let w = match it.next() {
            Some(d) if d.ends_with('w') => d.trim_end_matches('w').parse::<f32>().unwrap_or(0.0),
            Some(d) if d.ends_with('x') => d.trim_end_matches('x').parse::<f32>().unwrap_or(1.0) * 640.0,
            _ => 640.0,
        };
        // نفضّل أكبر عرض لا يتجاوز 1300
        let score = if w <= 1300.0 { w } else { 1300.0 - (w - 1300.0) / 100.0 };
        if best.as_ref().map_or(true, |(b, _)| score > *b) {
            best = Some((score, url.to_string()));
        }
    }
    best.map(|(_, u)| u)
}

/// مصدر الصورة لعنصر <img> (يدعم lazy-loading الشائع و srcset و <picture>).
pub fn image_src(n: &Node) -> Option<String> {
    if let Some(p) = parent(n) {
        if tag(&p) == Some("picture") {
            for k in p.children.borrow().iter() {
                if tag(k) == Some("source") {
                    let ty = attr(k, "type").unwrap_or_default().to_ascii_lowercase();
                    if ty.contains("avif") || ty.contains("jxl") || ty.contains("heic") {
                        continue;
                    }
                    if let Some(ss) = attr(k, "srcset").or_else(|| attr(k, "data-srcset")) {
                        if let Some(u) = pick_srcset(&ss) {
                            return Some(u);
                        }
                    }
                }
            }
        }
    }
    for k in ["data-src", "data-lazy-src", "data-original", "src"] {
        if let Some(v) = attr(n, k) {
            let v = v.trim();
            if !v.is_empty() && !v.starts_with("data:image/gif;base64,R0lGODlhAQABA") {
                return Some(v.to_string());
            }
        }
    }
    let ss = attr(n, "srcset").or_else(|| attr(n, "data-srcset"))?;
    pick_srcset(&ss)
}

pub fn outer_html(n: &Node) -> String {
    use html5ever::serialize::{serialize, SerializeOpts, TraversalScope};
    use markup5ever_rcdom::SerializableHandle;
    let mut out = Vec::new();
    let h: SerializableHandle = n.clone().into();
    let _ = serialize(&mut out, &h, SerializeOpts { traversal_scope: TraversalScope::IncludeNode, ..Default::default() });
    String::from_utf8_lossy(&out).to_string()
}

/// تعيين/تحديث سمة على عنصر.
pub fn set_attr(n: &Node, name: &str, val: &str) {
    use html5ever::tendril::StrTendril;
    use html5ever::{ns, Attribute, LocalName, QualName};
    if let NodeData::Element { attrs, .. } = &n.data {
        let mut a = attrs.borrow_mut();
        if let Some(x) = a.iter_mut().find(|x| &*x.name.local == name) {
            x.value = StrTendril::from_slice(val);
        } else {
            a.push(Attribute { name: QualName::new(None, ns!(), LocalName::from(name)), value: StrTendril::from_slice(val) });
        }
    }
}

pub fn remove_attr(n: &Node, name: &str) {
    if let NodeData::Element { attrs, .. } = &n.data {
        attrs.borrow_mut().retain(|x| &*x.name.local != name);
    }
}

/// يستبدل أبناء العنصر بنص واحد (لـ textarea).
pub fn set_text(n: &Node, text: &str) {
    use html5ever::tendril::StrTendril;
    for c in n.children.borrow().iter() {
        c.parent.set(None);
    }
    n.children.borrow_mut().clear();
    if !text.is_empty() {
        let t = markup5ever_rcdom::Node::new(NodeData::Text { contents: std::cell::RefCell::new(StrTendril::from_slice(text)) });
        t.parent.set(Some(std::rc::Rc::downgrade(n)));
        n.children.borrow_mut().push(t);
    }
}
