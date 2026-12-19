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

/// مصدر الصورة لعنصر <img> (يدعم lazy-loading الشائع و srcset).
pub fn image_src(n: &Node) -> Option<String> {
    for k in ["data-src", "data-lazy-src", "data-original", "src"] {
        if let Some(v) = attr(n, k) {
            let v = v.trim();
            if !v.is_empty() && !v.starts_with("data:image/gif;base64,R0lGODlhAQABA") {
                return Some(v.to_string());
            }
        }
    }
    let ss = attr(n, "srcset")?;
    ss.split(',').next()?.split_whitespace().next().map(String::from)
}
