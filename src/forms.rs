//! النماذج: جمع قيم الحقول وبناء طلب الإرسال، وتحديث حالة الاختيار.

use crate::dom::{self, Node};
use crate::layout::{control_kind, Ctl};

pub struct Submission {
    pub post: bool,
    pub url: String,
    pub body: String,
}

/// أقرب نموذج يحتوي العقدة (أو العقدة نفسها).
pub fn find_form(n: &Node) -> Option<Node> {
    let mut cur = Some(n.clone());
    while let Some(c) = cur {
        if dom::tag(&c) == Some("form") {
            return Some(c);
        }
        cur = dom::parent(&c);
    }
    None
}

fn option_value(o: &Node) -> String {
    dom::attr(o, "value").unwrap_or_else(|| dom::text_content(o).trim().to_string())
}

/// يجمع الحقول الناجحة (successful controls) بترتيب المستند.
pub fn collect(form: &Node, submitter: Option<&Node>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    dom::walk(form, &mut |n| {
        let Some(tag) = dom::tag(n) else { return };
        if !matches!(tag, "input" | "select" | "textarea" | "button") {
            return;
        }
        if dom::attr(n, "disabled").is_some() {
            return;
        }
        let name = dom::attr(n, "name").unwrap_or_default();
        if name.is_empty() {
            return;
        }
        let is_submitter = submitter.is_some_and(|s| std::rc::Rc::ptr_eq(s, n));
        match tag {
            "textarea" => out.push((name, dom::text_content(n))),
            "button" => {
                if is_submitter {
                    out.push((name, dom::attr(n, "value").unwrap_or_default()));
                }
            }
            "select" => {
                let mut first: Option<String> = None;
                let mut picked: Vec<String> = Vec::new();
                dom::walk(n, &mut |o| {
                    if dom::tag(o) == Some("option") && dom::attr(o, "disabled").is_none() {
                        if first.is_none() {
                            first = Some(option_value(o));
                        }
                        if dom::attr(o, "selected").is_some() {
                            picked.push(option_value(o));
                        }
                    }
                });
                if picked.is_empty() {
                    picked.extend(first);
                }
                for v in picked {
                    out.push((name.clone(), v));
                }
            }
            _ => match control_kind(n) {
                Some(Ctl::Check) | Some(Ctl::Radio) => {
                    if dom::attr(n, "checked").is_some() {
                        out.push((name, dom::attr(n, "value").unwrap_or_else(|| "on".into())));
                    }
                }
                Some(Ctl::Button) => {
                    if is_submitter {
                        out.push((name, dom::attr(n, "value").unwrap_or_default()));
                    }
                }
                _ => out.push((name, dom::attr(n, "value").unwrap_or_default())),
            },
        }
    });
    out
}

pub fn build(form: &Node, submitter: Option<&Node>, base: &str, doc_url: &str) -> Option<Submission> {
    let pairs = collect(form, submitter);
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in &pairs {
        ser.append_pair(k, v);
    }
    let body = ser.finish();
    let action = dom::attr(form, "action").unwrap_or_default();
    let target = if action.trim().is_empty() {
        doc_url.split('#').next().unwrap_or(doc_url).to_string()
    } else {
        crate::net::resolve(base, action.trim())?
    };
    let post = dom::attr(form, "method").is_some_and(|m| m.trim().eq_ignore_ascii_case("post"));
    if post {
        return Some(Submission { post: true, url: target, body });
    }
    let mut u = url::Url::parse(&target).ok()?;
    u.set_fragment(None);
    u.set_query(if body.is_empty() { None } else { Some(&body) });
    Some(Submission { post: false, url: u.to_string(), body: String::new() })
}

/// يحدد خيار radio ويلغي بقية المجموعة (نفس الاسم داخل نفس النموذج/المستند).
pub fn select_radio(n: &Node) {
    let name = dom::attr(n, "name").unwrap_or_default();
    let scope = find_form(n).unwrap_or_else(|| {
        let mut top = n.clone();
        while let Some(p) = dom::parent(&top) {
            top = p;
        }
        top
    });
    if !name.is_empty() {
        let mut others = Vec::new();
        dom::walk(&scope, &mut |o| {
            if !std::rc::Rc::ptr_eq(o, n) && control_kind(o) == Some(Ctl::Radio) && dom::attr(o, "name").as_deref() == Some(name.as_str()) {
                others.push(o.clone());
            }
        });
        for o in others {
            dom::remove_attr(&o, "checked");
        }
    }
    dom::set_attr(n, "checked", "");
}

/// ينقل التحديد في <select> إلى الخيار التالي (دورة).
pub fn cycle_select(sel: &Node) {
    let mut opts: Vec<Node> = Vec::new();
    dom::walk(sel, &mut |o| {
        if dom::tag(o) == Some("option") && dom::attr(o, "disabled").is_none() {
            opts.push(o.clone());
        }
    });
    if opts.is_empty() {
        return;
    }
    let cur = opts.iter().position(|o| dom::attr(o, "selected").is_some()).unwrap_or(0);
    for o in &opts {
        dom::remove_attr(o, "selected");
    }
    dom::set_attr(&opts[(cur + 1) % opts.len()], "selected", "");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(html: &str) -> Node {
        let dom = dom::parse(html);
        let f = dom::find_first(&dom.document, "form").unwrap();
        // نُبقي الشجرة حيّة عبر نسخ المقبض فقط (الأب يبقى مرتبطًا بالمستند)
        std::mem::forget(dom);
        f
    }

    #[test]
    fn builds_get_query() {
        let f = parse("<form action='/s' method=get><input name=q value='rust لغة'><input type=checkbox name=a checked><input type=checkbox name=b>\
            <select name=c><option value=1>one<option value=2 selected>two</select><textarea name=t>hi</textarea><input type=submit name=go value=Go></form>");
        let sub = build(&f, None, "https://x.test/a/", "https://x.test/a/").unwrap();
        assert!(!sub.post);
        assert!(sub.url.starts_with("https://x.test/s?q=rust+%D9%84%D8%BA%D8%A9&a=on&c=2&t=hi"), "{}", sub.url);
        assert!(!sub.url.contains("go="));
    }

    #[test]
    fn post_and_radio() {
        let f = parse("<form method=post><input type=radio name=g value=1 checked><input type=radio name=g value=2><input name=x value=y></form>");
        let mut radios = Vec::new();
        dom::walk(&f, &mut |n| {
            if dom::attr(n, "type").as_deref() == Some("radio") {
                radios.push(n.clone());
            }
        });
        select_radio(&radios[1]);
        let sub = build(&f, None, "https://x.test/", "https://x.test/p").unwrap();
        assert!(sub.post);
        assert_eq!(sub.url, "https://x.test/p");
        assert_eq!(sub.body, "g=2&x=y");
    }
}
