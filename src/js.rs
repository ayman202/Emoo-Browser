//! دمج محرك JavaScript (Boa) مع شجرة DOM الخاصة بالمتصفح.
//! الدوال الأولية (`__*`) مكتوبة بـ Rust هنا، وواجهة DOM/BOM الكاملة في `prelude.js`.

use crate::css::{matches_any, parse_selector_list, Complex};
use crate::dom;
use boa_engine::{Context, JsArgs, JsResult, JsString, JsValue, NativeFunction, Source, object::builtins::JsArray};
use html5ever::serialize::{serialize, SerializeOpts, TraversalScope};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{local_name, ns, parse_fragment, Attribute, LocalName, ParseOpts, QualName};
use markup5ever_rcdom::{Handle, Node as RcNode, NodeData, RcDom, SerializableHandle};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::time::Instant;

static WAKER: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// تسجّله النافذة لإيقاظ حلقة الأحداث عند انتهاء طلب شبكة.
pub fn set_waker(f: Box<dyn Fn() + Send + Sync>) {
    let _ = WAKER.set(f);
}

fn js_quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\u{2028}' => o.push_str("\\u2028"),
            '\u{2029}' => o.push_str("\\u2029"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

type Node = Handle;

pub struct State {
    nodes: Vec<Node>,
    ids: HashMap<usize, i32>,
    dirty: bool,
    nav: Option<String>,
    reload: bool,
    submit: Option<i32>,
    net_tx: Sender<crate::net::JsResponse>,
    net_rx: Receiver<crate::net::JsResponse>,
    net_pending: usize,
    rects: HashMap<usize, [f32; 4]>,
    scroll_y: f32,
    url: String,
    ready: &'static str,
    start: Instant,
}

impl State {
    fn id_of(&mut self, n: &Node) -> i32 {
        let k = Rc::as_ptr(n) as usize;
        if let Some(i) = self.ids.get(&k) {
            return *i;
        }
        let i = self.nodes.len() as i32;
        self.nodes.push(n.clone());
        self.ids.insert(k, i);
        i
    }
    fn get(&self, id: i32) -> Option<Node> {
        if id < 0 { None } else { self.nodes.get(id as usize).cloned() }
    }
}

thread_local! {
    static CUR: RefCell<Option<Rc<RefCell<State>>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let rc = CUR.with(|c| c.borrow().clone()).expect("حالة JS غير مهيأة");
    let mut st = rc.borrow_mut();
    f(&mut st)
}

struct Guard(Option<Rc<RefCell<State>>>);
impl Drop for Guard {
    fn drop(&mut self) {
        let prev = self.0.take();
        CUR.with(|c| *c.borrow_mut() = prev);
    }
}
fn enter(state: &Rc<RefCell<State>>) -> Guard {
    Guard(CUR.with(|c| c.borrow_mut().replace(state.clone())))
}

// ───────────────────────── عمليات DOM ─────────────────────────

fn new_element(tag: &str) -> Node {
    RcNode::new(NodeData::Element {
        name: QualName::new(None, ns!(html), LocalName::from(tag)),
        attrs: RefCell::new(Vec::new()),
        template_contents: RefCell::new(None),
        mathml_annotation_xml_integration_point: false,
    })
}
fn new_text(s: &str) -> Node {
    RcNode::new(NodeData::Text { contents: RefCell::new(StrTendril::from_slice(s)) })
}
fn new_comment(s: &str) -> Node {
    RcNode::new(NodeData::Comment { contents: StrTendril::from_slice(s) })
}

fn detach(n: &Node) {
    if let Some(p) = dom::parent(n) {
        p.children.borrow_mut().retain(|c| !Rc::ptr_eq(c, n));
    }
    n.parent.set(None);
}

fn is_ancestor(anc: &Node, n: &Node) -> bool {
    let mut cur = Some(n.clone());
    while let Some(c) = cur {
        if Rc::ptr_eq(&c, anc) {
            return true;
        }
        cur = dom::parent(&c);
    }
    false
}

fn append(p: &Node, c: &Node) {
    if is_ancestor(c, p) {
        return;
    }
    detach(c);
    c.parent.set(Some(Rc::downgrade(p)));
    p.children.borrow_mut().push(c.clone());
}

fn insert_before(p: &Node, c: &Node, r: &Node) {
    if is_ancestor(c, p) || Rc::ptr_eq(c, r) {
        return;
    }
    detach(c);
    let idx = p.children.borrow().iter().position(|x| Rc::ptr_eq(x, r));
    c.parent.set(Some(Rc::downgrade(p)));
    match idx {
        Some(i) => p.children.borrow_mut().insert(i, c.clone()),
        None => p.children.borrow_mut().push(c.clone()),
    }
}

fn clear_children(n: &Node) {
    for c in n.children.borrow().iter() {
        c.parent.set(None);
    }
    n.children.borrow_mut().clear();
}

fn set_attr(n: &Node, name: &str, val: &str) {
    if let NodeData::Element { attrs, .. } = &n.data {
        let mut a = attrs.borrow_mut();
        if let Some(x) = a.iter_mut().find(|x| &*x.name.local == name) {
            x.value = StrTendril::from_slice(val);
        } else {
            a.push(Attribute { name: QualName::new(None, ns!(), LocalName::from(name)), value: StrTendril::from_slice(val) });
        }
    }
}

fn remove_attr(n: &Node, name: &str) {
    if let NodeData::Element { attrs, .. } = &n.data {
        attrs.borrow_mut().retain(|x| &*x.name.local != name);
    }
}

fn clone_node(n: &Node, deep: bool) -> Node {
    let c = match &n.data {
        NodeData::Element { name, attrs, .. } => RcNode::new(NodeData::Element {
            name: name.clone(),
            attrs: RefCell::new(attrs.borrow().clone()),
            template_contents: RefCell::new(None),
            mathml_annotation_xml_integration_point: false,
        }),
        NodeData::Text { contents } => new_text(&contents.borrow()),
        NodeData::Comment { contents } => new_comment(contents),
        _ => new_text(""),
    };
    if deep {
        for k in n.children.borrow().iter() {
            append(&c, &clone_node(k, true));
        }
    }
    c
}

fn serialize_node(n: &Node, scope: TraversalScope) -> String {
    let mut out = Vec::new();
    let h: SerializableHandle = n.clone().into();
    let _ = serialize(&mut out, &h, SerializeOpts { traversal_scope: scope, ..Default::default() });
    String::from_utf8_lossy(&out).to_string()
}

fn set_inner_html(target: &Node, html: &str) {
    let ctx_name = QualName::new(None, ns!(html), local_name!("div"));
    let Ok(dom) = parse_fragment(RcDom::default(), ParseOpts::default(), ctx_name, vec![], false).from_utf8().read_from(&mut html.as_bytes()) else {
        return;
    };
    let kids: Vec<Node> = match dom.document.children.borrow().first() {
        Some(root) => root.children.borrow().clone(),
        None => Vec::new(),
    };
    clear_children(target);
    for k in kids {
        append(target, &k);
    }
}

fn query_walk(root: &Node, list: &[Complex], all: bool, out: &mut Vec<Node>) -> bool {
    for c in root.children.borrow().iter() {
        if dom::is_element(c) && matches_any(list, c) {
            out.push(c.clone());
            if !all {
                return true;
            }
        }
        if query_walk(c, list, all, out) {
            return true;
        }
    }
    false
}

// ───────────────────────── الدوال الأولية ─────────────────────────

fn ai(a: &[JsValue], i: usize, c: &mut Context) -> JsResult<i32> {
    a.get_or_undefined(i).to_i32(c)
}
fn asr(a: &[JsValue], i: usize, c: &mut Context) -> JsResult<String> {
    Ok(a.get_or_undefined(i).to_string(c)?.to_std_string_escaped())
}
fn jstr(s: &str) -> JsValue {
    JsValue::from(JsString::from(s))
}
fn ids_array(ids: Vec<i32>, c: &mut Context) -> JsValue {
    JsArray::from_iter(ids.into_iter().map(JsValue::from), c).into()
}

type Args<'a> = &'a [JsValue];

fn n_kind(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    Ok(JsValue::from(with(|s| {
        s.get(id).map_or(0, |n| match &n.data {
            NodeData::Element { .. } => 1,
            NodeData::Text { .. } => 3,
            NodeData::Comment { .. } => 8,
            NodeData::Document => 9,
            _ => 10,
        })
    })))
}
fn n_tag(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    Ok(jstr(&with(|s| s.get(id).and_then(|n| dom::tag(&n).map(|t| t.to_string())).unwrap_or_else(|| "#node".into()))))
}
fn n_attr(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let name = asr(a, 1, c)?;
    Ok(match with(|s| s.get(id).and_then(|n| dom::attr(&n, &name))) {
        Some(v) => jstr(&v),
        None => JsValue::null(),
    })
}
fn n_set_attr(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let (name, val) = (asr(a, 1, c)?, asr(a, 2, c)?);
    with(|s| {
        if let Some(n) = s.get(id) {
            set_attr(&n, &name, &val);
            s.dirty = true;
        }
    });
    Ok(JsValue::undefined())
}
fn n_remove_attr(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let name = asr(a, 1, c)?;
    with(|s| {
        if let Some(n) = s.get(id) {
            remove_attr(&n, &name);
            s.dirty = true;
        }
    });
    Ok(JsValue::undefined())
}
fn n_attr_names(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let names: Vec<String> = with(|s| match s.get(id).as_ref().map(|n| &n.data) {
        Some(NodeData::Element { attrs, .. }) => attrs.borrow().iter().map(|x| x.name.local.to_string()).collect(),
        _ => vec![],
    });
    Ok(JsArray::from_iter(names.iter().map(|n| jstr(n)), c).into())
}
fn n_children(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let ids = with(|s| {
        let kids = s.get(id).map(|n| n.children.borrow().clone()).unwrap_or_default();
        kids.iter().map(|k| s.id_of(k)).collect::<Vec<_>>()
    });
    Ok(ids_array(ids, c))
}
fn n_parent(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    Ok(JsValue::from(with(|s| match s.get(id).and_then(|n| dom::parent(&n)) {
        Some(p) => s.id_of(&p),
        None => -1,
    })))
}
fn n_text(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    Ok(jstr(&with(|s| s.get(id).map(|n| dom::text_content(&n)).unwrap_or_default())))
}
fn n_set_text(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let t = asr(a, 1, c)?;
    with(|s| {
        if let Some(n) = s.get(id) {
            match &n.data {
                NodeData::Text { contents } => *contents.borrow_mut() = StrTendril::from_slice(&t),
                NodeData::Element { .. } => {
                    clear_children(&n);
                    if !t.is_empty() {
                        append(&n, &new_text(&t));
                    }
                }
                _ => {}
            }
            s.dirty = true;
        }
    });
    Ok(JsValue::undefined())
}
fn n_data(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    Ok(jstr(&with(|s| match s.get(id).as_ref().map(|n| &n.data) {
        Some(NodeData::Text { contents }) => contents.borrow().to_string(),
        Some(NodeData::Comment { contents }) => contents.to_string(),
        _ => String::new(),
    })))
}
fn n_set_data(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let t = asr(a, 1, c)?;
    with(|s| {
        if let Some(n) = s.get(id) {
            if let NodeData::Text { contents } = &n.data {
                *contents.borrow_mut() = StrTendril::from_slice(&t);
                s.dirty = true;
            }
        }
    });
    Ok(JsValue::undefined())
}
fn n_inner_html(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    Ok(jstr(&with(|s| s.get(id).map(|n| serialize_node(&n, TraversalScope::ChildrenOnly(None))).unwrap_or_default())))
}
fn n_outer_html(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    Ok(jstr(&with(|s| s.get(id).map(|n| serialize_node(&n, TraversalScope::IncludeNode)).unwrap_or_default())))
}
fn n_set_inner_html(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let h = asr(a, 1, c)?;
    with(|s| {
        if let Some(n) = s.get(id) {
            set_inner_html(&n, &h);
            s.dirty = true;
        }
    });
    Ok(JsValue::undefined())
}
fn n_create(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let t = asr(a, 0, c)?;
    Ok(JsValue::from(with(|s| s.id_of(&new_element(&t)))))
}
fn n_create_text(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let t = asr(a, 0, c)?;
    Ok(JsValue::from(with(|s| s.id_of(&new_text(&t)))))
}
fn n_create_comment(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let t = asr(a, 0, c)?;
    Ok(JsValue::from(with(|s| s.id_of(&new_comment(&t)))))
}
fn n_append(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let (p, ch) = (ai(a, 0, c)?, ai(a, 1, c)?);
    with(|s| {
        if let (Some(p), Some(ch)) = (s.get(p), s.get(ch)) {
            append(&p, &ch);
            s.dirty = true;
        }
    });
    Ok(JsValue::undefined())
}
fn n_insert_before(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let (p, ch, r) = (ai(a, 0, c)?, ai(a, 1, c)?, ai(a, 2, c)?);
    with(|s| {
        if let (Some(p), Some(ch), Some(r)) = (s.get(p), s.get(ch), s.get(r)) {
            insert_before(&p, &ch, &r);
            s.dirty = true;
        }
    });
    Ok(JsValue::undefined())
}
fn n_remove(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    with(|s| {
        if let Some(n) = s.get(id) {
            detach(&n);
            s.dirty = true;
        }
    });
    Ok(JsValue::undefined())
}
fn n_clone(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let deep = a.get_or_undefined(1).to_boolean();
    Ok(JsValue::from(with(|s| match s.get(id) {
        Some(n) => {
            let cl = clone_node(&n, deep);
            s.id_of(&cl)
        }
        None => -1,
    })))
}
fn n_query(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let sel = asr(a, 1, c)?;
    let all = a.get_or_undefined(2).to_boolean();
    let Some(list) = parse_selector_list(&sel) else { return Ok(ids_array(vec![], c)) };
    let ids = with(|s| {
        let mut out = Vec::new();
        if let Some(root) = s.get(id) {
            query_walk(&root, &list, all, &mut out);
        }
        out.iter().map(|n| s.id_of(n)).collect::<Vec<_>>()
    });
    Ok(ids_array(ids, c))
}
fn n_matches(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let sel = asr(a, 1, c)?;
    let Some(list) = parse_selector_list(&sel) else { return Ok(JsValue::from(false)) };
    Ok(JsValue::from(with(|s| s.get(id).map_or(false, |n| dom::is_element(&n) && matches_any(&list, &n)))))
}
fn n_closest(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let sel = asr(a, 1, c)?;
    let Some(list) = parse_selector_list(&sel) else { return Ok(JsValue::from(-1)) };
    Ok(JsValue::from(with(|s| {
        let mut cur = s.get(id);
        while let Some(n) = cur {
            if dom::is_element(&n) && matches_any(&list, &n) {
                return s.id_of(&n);
            }
            cur = dom::parent(&n);
        }
        -1
    })))
}
fn n_by_id(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let want = asr(a, 0, c)?;
    Ok(JsValue::from(with(|s| {
        let root = s.get(0).unwrap();
        let mut found = None;
        dom::walk(&root, &mut |n| {
            if found.is_none() && dom::is_element(n) && dom::attr(n, "id").as_deref() == Some(want.as_str()) {
                found = Some(n.clone());
            }
        });
        found.map_or(-1, |n| s.id_of(&n))
    })))
}
fn n_log(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let lvl = asr(a, 0, c)?;
    let msg = asr(a, 1, c)?;
    eprintln!("[js:{lvl}] {msg}");
    Ok(JsValue::undefined())
}
fn n_now(_: &JsValue, _a: Args, _c: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(with(|s| s.start.elapsed().as_secs_f64() * 1000.0)))
}
fn n_ua(_: &JsValue, _a: Args, _c: &mut Context) -> JsResult<JsValue> {
    Ok(jstr(crate::net::UA))
}
fn n_base_url(_: &JsValue, _a: Args, _c: &mut Context) -> JsResult<JsValue> {
    Ok(jstr(&with(|s| s.url.clone())))
}
fn n_ready_state(_: &JsValue, _a: Args, _c: &mut Context) -> JsResult<JsValue> {
    Ok(jstr(with(|s| s.ready)))
}
fn n_nav(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let u = asr(a, 0, c)?;
    with(|s| {
        if let Some(abs) = crate::net::resolve(&s.url, &u) {
            s.nav = Some(abs);
        }
    });
    Ok(JsValue::undefined())
}
fn n_submit_form(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    with(|s| s.submit = Some(id));
    Ok(JsValue::undefined())
}
fn n_net_start(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)? as u32;
    let url = asr(a, 1, c)?;
    let method = asr(a, 2, c)?;
    let hdrs = asr(a, 3, c)?;
    let body = if a.get_or_undefined(4).is_null_or_undefined() { None } else { Some(asr(a, 4, c)?) };
    let headers: Vec<(String, String)> = hdrs
        .lines()
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect();
    let (tx, page_url) = with(|s| {
        s.net_pending += 1;
        (s.net_tx.clone(), s.url.clone())
    });
    let req = crate::net::JsRequest { id, url, method, headers, body, page_url };
    std::thread::spawn(move || {
        let r = crate::net::js_request(&req);
        let _ = tx.send(r);
        if let Some(w) = WAKER.get() {
            w();
        }
    });
    Ok(JsValue::undefined())
}
fn n_rect(_: &JsValue, a: Args, c: &mut Context) -> JsResult<JsValue> {
    let id = ai(a, 0, c)?;
    let r = with(|s| s.get(id).and_then(|n| s.rects.get(&(Rc::as_ptr(&n) as usize)).copied()).unwrap_or([0.0; 4]));
    Ok(JsArray::from_iter(r.iter().map(|v| JsValue::from(*v as f64)), c).into())
}
fn n_scroll_y(_: &JsValue, _a: Args, _c: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(with(|s| s.scroll_y) as f64))
}
fn n_reload(_: &JsValue, _a: Args, _c: &mut Context) -> JsResult<JsValue> {
    with(|s| s.reload = true);
    Ok(JsValue::undefined())
}

// ───────────────────────── المحرك ─────────────────────────

pub struct JsRuntime {
    ctx: Context,
    state: Rc<RefCell<State>>,
}

macro_rules! reg {
    ($ctx:expr, $name:literal, $n:expr, $f:expr) => {
        $ctx.register_global_callable(JsString::from($name), $n, NativeFunction::from_fn_ptr($f)).expect("تسجيل دالة JS");
    };
}

impl JsRuntime {
    pub fn new(document: &Node, url: &str, viewport: (f32, f32), dpr: f32) -> Option<JsRuntime> {
        let (net_tx, net_rx) = channel();
        let state = Rc::new(RefCell::new(State {
            nodes: Vec::new(),
            ids: HashMap::new(),
            dirty: false,
            nav: None,
            reload: false,
            submit: None,
            net_tx,
            net_rx,
            net_pending: 0,
            rects: HashMap::new(),
            scroll_y: 0.0,
            url: url.to_string(),
            ready: "loading",
            start: Instant::now(),
        }));
        state.borrow_mut().id_of(document); // المعرّف 0
        let mut ctx = Context::default();
        {
            let limits = ctx.runtime_limits_mut();
            limits.set_loop_iteration_limit(3_000_000);
            limits.set_recursion_limit(250);
        }
        reg!(ctx, "__kind", 1, n_kind);
        reg!(ctx, "__tag", 1, n_tag);
        reg!(ctx, "__attr", 2, n_attr);
        reg!(ctx, "__setAttr", 3, n_set_attr);
        reg!(ctx, "__removeAttr", 2, n_remove_attr);
        reg!(ctx, "__attrNames", 1, n_attr_names);
        reg!(ctx, "__children", 1, n_children);
        reg!(ctx, "__parent", 1, n_parent);
        reg!(ctx, "__text", 1, n_text);
        reg!(ctx, "__setText", 2, n_set_text);
        reg!(ctx, "__data", 1, n_data);
        reg!(ctx, "__setData", 2, n_set_data);
        reg!(ctx, "__innerHTML", 1, n_inner_html);
        reg!(ctx, "__outerHTML", 1, n_outer_html);
        reg!(ctx, "__setInnerHTML", 2, n_set_inner_html);
        reg!(ctx, "__create", 1, n_create);
        reg!(ctx, "__createText", 1, n_create_text);
        reg!(ctx, "__createComment", 1, n_create_comment);
        reg!(ctx, "__append", 2, n_append);
        reg!(ctx, "__insertBefore", 3, n_insert_before);
        reg!(ctx, "__remove", 1, n_remove);
        reg!(ctx, "__clone", 2, n_clone);
        reg!(ctx, "__query", 3, n_query);
        reg!(ctx, "__matches", 2, n_matches);
        reg!(ctx, "__closest", 2, n_closest);
        reg!(ctx, "__byId", 1, n_by_id);
        reg!(ctx, "__log", 2, n_log);
        reg!(ctx, "__now", 0, n_now);
        reg!(ctx, "__ua", 0, n_ua);
        reg!(ctx, "__baseURL", 0, n_base_url);
        reg!(ctx, "__readyState", 0, n_ready_state);
        reg!(ctx, "__nav", 1, n_nav);
        reg!(ctx, "__reload", 0, n_reload);
        reg!(ctx, "__rect", 1, n_rect);
        reg!(ctx, "__scrollY", 0, n_scroll_y);
        reg!(ctx, "__netStart", 5, n_net_start);
        reg!(ctx, "__submitForm", 1, n_submit_form);
        let mut rt = JsRuntime { ctx, state };
        let _g = enter(&rt.state);
        if let Err(e) = rt.ctx.eval(Source::from_bytes(include_str!("prelude.js"))) {
            eprintln!("[js] فشل تحميل prelude: {e}");
            return None;
        }
        let init = format!(
            "innerWidth={w};innerHeight={h};outerWidth={w};outerHeight={h};devicePixelRatio={d};scrollX=0;pageXOffset=0;",
            w = viewport.0.round(),
            h = viewport.1.round(),
            d = dpr
        );
        let _ = rt.ctx.eval(Source::from_bytes(&init));
        drop(_g);
        Some(rt)
    }

    fn eval(&mut self, code: &str, label: &str) -> Option<JsValue> {
        let _g = enter(&self.state);
        let r = match self.ctx.eval(Source::from_bytes(code)) {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("[js error] {label}: {e}");
                None
            }
        };
        let _ = self.ctx.run_jobs();
        r
    }

    pub fn run_script(&mut self, code: &str, label: &str) {
        self.eval(code, label);
    }

    pub fn set_ready(&mut self, r: &'static str) {
        self.state.borrow_mut().ready = r;
    }

    pub fn fire(&mut self, target: &str, ty: &str) {
        self.eval(&format!("__fire('{target}','{ty}')"), ty);
    }

    /// يرسل حدث click إلى العقدة. يرجع true إذا لم يمنع السكربت السلوك الافتراضي.
    pub fn click(&mut self, node: &Node, x: f32, y: f32) -> bool {
        let id = self.state.borrow_mut().id_of(node);
        let v = self.eval(&format!("__nativeEvent({id},'click',{x:.0},{y:.0})"), "click");
        match v {
            Some(v) => v.to_boolean(),
            None => true,
        }
    }

    /// ينفّذ المؤقتات المستحقة؛ يرجع المدة (مللي ثانية) حتى أقرب مؤقت تالٍ.
    fn poll_net(&mut self) {
        loop {
            let r = {
                let st = self.state.borrow();
                st.net_rx.try_recv().ok()
            };
            let Some(r) = r else { break };
            {
                let mut st = self.state.borrow_mut();
                st.net_pending = st.net_pending.saturating_sub(1);
            }
            let err = match &r.error {
                Some(e) => js_quote(e),
                None => "null".to_string(),
            };
            let code = format!(
                "__netDone({},{},{},{},{},{},{},{})",
                r.id,
                r.error.is_none(),
                r.status,
                js_quote(&r.status_text),
                js_quote(&r.headers),
                js_quote(&r.body),
                js_quote(&r.url),
                err
            );
            self.eval(&code, "fetch");
        }
    }

    pub fn tick(&mut self) -> Option<f64> {
        self.poll_net();
        let pending = self.state.borrow().net_pending > 0;
        let v = self.eval("__tick()", "timers")?;
        let _g = enter(&self.state);
        let ms = v.to_number(&mut self.ctx).ok()?;
        let ms = if ms < 0.0 { None } else { Some(ms) };
        if pending { Some(ms.map_or(80.0, |m| m.min(80.0))) } else { ms }
    }

    /// يحدّث مستطيلات العناصر (بوحدات CSS) لـ getBoundingClientRect وoffsetWidth.
    pub fn set_rects(&mut self, regions: &[(usize, [f32; 4])]) {
        let mut st = self.state.borrow_mut();
        st.rects.clear();
        for (k, r) in regions {
            st.rects.insert(*k, *r);
        }
    }

    pub fn set_scroll(&mut self, y: f32) {
        self.state.borrow_mut().scroll_y = y;
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.state.borrow_mut().dirty)
    }
    pub fn take_nav(&mut self) -> Option<String> {
        self.state.borrow_mut().nav.take()
    }
    /// حدث بسيط (input/change/submit) على العقدة؛ يرجع false إذا مُنع السلوك الافتراضي.
    pub fn dispatch_simple(&mut self, node: &Node, ty: &str) -> bool {
        let id = self.state.borrow_mut().id_of(node);
        match self.eval(&format!("__simple({id},'{ty}')"), ty) {
            Some(v) => v.to_boolean(),
            None => true,
        }
    }
    pub fn take_submit(&mut self) -> Option<Node> {
        let id = self.state.borrow_mut().submit.take()?;
        self.state.borrow().get(id)
    }
    pub fn take_reload(&mut self) -> bool {
        std::mem::take(&mut self.state.borrow_mut().reload)
    }
}
