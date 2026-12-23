use emoo_html::{ArenaDom, NodeId};
use emoo_layout::LayoutBox;
use rustc_hash::FxHashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    Click,
    Input,
    Submit,
    KeyDown,
    Focus,
    Blur,
    Load,
}

#[derive(Debug, Clone)]
pub struct DomEvent {
    pub kind: EventKind,
    pub target: NodeId,
    pub bubbles: bool,
    pub default_prevented: bool,
    pub propagation_stopped: bool,
    pub payload: String,
}

impl DomEvent {
    pub fn new(kind: EventKind, target: NodeId, payload: impl Into<String>) -> Self {
        Self {
            kind,
            target,
            bubbles: !matches!(kind, EventKind::Focus | EventKind::Blur | EventKind::Load),
            default_prevented: false,
            propagation_stopped: false,
            payload: payload.into(),
        }
    }

    pub fn prevent_default(&mut self) {
        self.default_prevented = true;
    }

    pub fn stop_propagation(&mut self) {
        self.propagation_stopped = true;
    }
}

/// تحديد أعمق عنصر تحت إحداثيات النقر (x, y) على الشاشة
pub fn hit_test(root: &LayoutBox, x: f32, y: f32) -> Option<NodeId> {
    let r = root.rect;
    let inside = x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height;
    if !inside {
        return None;
    }
    for child in root.children.iter().rev() {
        if let Some(hit) = hit_test(child, x, y) {
            return Some(hit);
        }
    }
    Some(root.node_id)
}

/// توزيع الحدث صعوداً عبر شجرة DOM (Bubbling Phase)
pub struct EventDispatcher {
    listeners: FxHashMap<(NodeId, EventKind), Vec<Box<dyn FnMut(&mut DomEvent)>>>,
}

impl Default for EventDispatcher {
    fn default() -> Self {
        Self { listeners: FxHashMap::default() }
    }
}

impl EventDispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on(
        &mut self,
        node: NodeId,
        kind: EventKind,
        handler: impl FnMut(&mut DomEvent) + 'static,
    ) {
        self.listeners.entry((node, kind)).or_default().push(Box::new(handler));
    }

    pub fn dispatch(&mut self, dom: &ArenaDom, event: &mut DomEvent) {
        let mut current = Some(event.target);
        while let Some(node_id) = current {
            if let Some(handlers) = self.listeners.get_mut(&(node_id, event.kind)) {
                for handler in handlers.iter_mut() {
                    handler(event);
                    if event.propagation_stopped {
                        return;
                    }
                }
            }
            if !event.bubbles {
                break;
            }
            current = dom.get(node_id).and_then(|n| n.parent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use emoo_html::parse_html;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn bubbles_click_from_button_to_parent() {
        let dom = parse_html("<div id='wrap'><button id='btn'>Go</button></div>");
        let wrap = dom.get_element_by_id("wrap").unwrap();
        let btn = dom.get_element_by_id("btn").unwrap();
        let hits = Rc::new(Cell::new(0u32));
        let h1 = Rc::clone(&hits);
        let h2 = Rc::clone(&hits);

        let mut dispatcher = EventDispatcher::new();
        dispatcher.on(btn, EventKind::Click, move |_| h1.set(h1.get() + 1));
        dispatcher.on(wrap, EventKind::Click, move |_| h2.set(h2.get() + 1));

        let mut ev = DomEvent::new(EventKind::Click, btn, "");
        dispatcher.dispatch(&dom, &mut ev);
        assert_eq!(hits.get(), 2);
    }
}
