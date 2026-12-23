use rustc_hash::FxHashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

#[derive(Debug, Clone)]
pub enum NodeKind {
    Document,
    Element {
        tag: String,
        attrs: FxHashMap<String, String>,
    },
    Text(String),
}

#[derive(Debug, Clone)]
pub struct DomNode {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub kind: NodeKind,
}

impl DomNode {
    pub fn tag_name(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Element { tag, .. } => Some(tag.as_str()),
            _ => None,
        }
    }

    pub fn attr(&self, key: &str) -> Option<&str> {
        match &self.kind {
            NodeKind::Element { attrs, .. } => attrs.get(key).map(String::as_str),
            _ => None,
        }
    }

    pub fn has_class(&self, cls: &str) -> bool {
        self.attr("class")
            .map(|c| c.split_whitespace().any(|part| part == cls))
            .unwrap_or(false)
    }
}

/// شجرة DOM خطّية متوافقة مع الكاش للمعالج (بدون Garbage Collector)
#[derive(Debug, Default)]
pub struct ArenaDom {
    nodes: Vec<DomNode>,
}

impl ArenaDom {
    pub fn new() -> Self {
        Self {
            nodes: vec![DomNode {
                id: NodeId(0),
                parent: None,
                children: Vec::new(),
                kind: NodeKind::Document,
            }],
        }
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    pub fn create_element(
        &mut self,
        parent: NodeId,
        tag: impl Into<String>,
        attrs: FxHashMap<String, String>,
    ) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(DomNode {
            id,
            parent: Some(parent),
            children: Vec::new(),
            kind: NodeKind::Element {
                tag: tag.into().to_ascii_lowercase(),
                attrs,
            },
        });
        if let Some(p) = self.nodes.get_mut(parent.0 as usize) {
            p.children.push(id);
        }
        id
    }

    pub fn create_text(&mut self, parent: NodeId, content: impl Into<String>) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(DomNode {
            id,
            parent: Some(parent),
            children: Vec::new(),
            kind: NodeKind::Text(content.into()),
        });
        if let Some(p) = self.nodes.get_mut(parent.0 as usize) {
            p.children.push(id);
        }
        id
    }

    pub fn get(&self, id: NodeId) -> Option<&DomNode> {
        self.nodes.get(id.0 as usize)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn extract_text(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out);
        out
    }

    fn collect_text(&self, id: NodeId, out: &mut String) {
        let Some(node) = self.get(id) else { return };
        match &node.kind {
            NodeKind::Text(t) => out.push_str(t),
            _ => {
                for &child in &node.children {
                    self.collect_text(child, out);
                }
            }
        }
    }

    /// البحث عن عنصر عبر معرفه id
    pub fn get_element_by_id(&self, target_id: &str) -> Option<NodeId> {
        self.nodes.iter().find_map(|n| {
            if n.attr("id") == Some(target_id) {
                Some(n.id)
            } else {
                None
            }
        })
    }

    /// استخراج جميع أكواد CSS المضمّنة داخل وسوم <style>
    pub fn collect_inline_styles(&self) -> String {
        let mut css = String::new();
        for node in &self.nodes {
            if node.tag_name() == Some("style") {
                css.push_str(&self.extract_text(node.id));
                css.push('
');
            }
        }
        css
    }
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input"
            | "link" | "meta" | "param" | "source" | "track" | "wbr"
    )
}

pub fn decode_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", """)
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

/// محلل HTML5 فعلي يحوّل النص إلى شجرة ArenaDom متوازنة
pub fn parse_html(input: &str) -> ArenaDom {
    let mut dom = ArenaDom::new();
    let mut stack: Vec<NodeId> = vec![dom.root()];
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Comments <!-- ... -->
            if input[i..].starts_with("<!--") {
                if let Some(end) = input[i + 4..].find("-->") {
                    i += 4 + end + 3;
                    continue;
                }
                break;
            }
            // Doctype
            if input[i..].starts_with("<!") || input[i..].starts_with("<?") {
                if let Some(end) = input[i..].find('>') {
                    i += end + 1;
                    continue;
                }
                break;
            }
            // Closing tag
            if i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                if let Some(end) = input[i + 2..].find('>') {
                    let close_name = input[i + 2..i + 2 + end].trim().to_ascii_lowercase();
                    while stack.len() > 1 {
                        let top = *stack.last().unwrap();
                        let matches = dom.get(top).and_then(|n| n.tag_name()) == Some(close_name.as_str());
                        stack.pop();
                        if matches {
                            break;
                        }
                    }
                    i += 2 + end + 1;
                    continue;
                }
            }

            // Opening / self-closing tag
            if let Some(end) = input[i + 1..].find('>') {
                let raw_inside = input[i + 1..i + 1 + end].trim();
                let self_closing = raw_inside.ends_with('/');
                let inside = raw_inside.trim_end_matches('/').trim();
                let (tag, attrs) = parse_tag_and_attrs(inside);
                if !tag.is_empty() {
                    let parent = *stack.last().unwrap();
                    let node_id = dom.create_element(parent, tag.clone(), attrs);
                    let is_void = self_closing || is_void_tag(&tag);
                    i += 1 + end + 1;

                    if matches!(tag.as_str(), "script" | "style") && !is_void {
                        let needle = format!("</{tag}");
                        let lower_rest = input[i..].to_ascii_lowercase();
                        if let Some(raw_end) = lower_rest.find(&needle) {
                            let raw_text = &input[i..i + raw_end];
                            if !raw_text.trim().is_empty() {
                                dom.create_text(node_id, raw_text.to_owned());
                            }
                            if let Some(gt) = input[i + raw_end..].find('>') {
                                i += raw_end + gt + 1;
                            } else {
                                i = bytes.len();
                            }
                        } else {
                            i = bytes.len();
                        }
                    } else if !is_void {
                        stack.push(node_id);
                    }
                    continue;
                }
            }
        }

        // Text node
        let next_lt = input[i..].find('<').map(|off| i + off).unwrap_or(bytes.len());
        let raw_text = &input[i..next_lt];
        if !raw_text.trim().is_empty() {
            let parent = *stack.last().unwrap();
            let decoded = decode_entities(raw_text);
            dom.create_text(parent, decoded.trim().to_owned());
        }
        i = next_lt;
    }

    dom
}

fn parse_tag_and_attrs(src: &str) -> (String, FxHashMap<String, String>) {
    let mut chars = src.char_indices().peekable();
    let mut tag = String::new();
    while let Some(&(_, ch)) = chars.peek() {
        if ch.is_ascii_whitespace() {
            break;
        }
        tag.push(ch.to_ascii_lowercase());
        chars.next();
    }

    let mut attrs = FxHashMap::default();
    while let Some(&(_, ch)) = chars.peek() {
        if ch.is_ascii_whitespace() {
            chars.next();
            continue;
        }
        let mut name = String::new();
        while let Some(&(_, c)) = chars.peek() {
            if c == '=' || c.is_ascii_whitespace() {
                break;
            }
            name.push(c.to_ascii_lowercase());
            chars.next();
        }
        if name.is_empty() {
            chars.next();
            continue;
        }
        while let Some(&(_, c)) = chars.peek() {
            if c.is_ascii_whitespace() {
                chars.next();
            } else {
                break;
            }
        }
        let mut value = String::new();
        if matches!(chars.peek(), Some(&(_, '='))) {
            chars.next();
            while let Some(&(_, c)) = chars.peek() {
                if c.is_ascii_whitespace() {
                    chars.next();
                } else {
                    break;
                }
            }
            if let Some(&(_, quote)) = chars.peek() {
                if quote == '"' || quote == ''' {
                    chars.next();
                    while let Some((_, c)) = chars.next() {
                        if c == quote {
                            break;
                        }
                        value.push(c);
                    }
                } else {
                    while let Some(&(_, c)) = chars.peek() {
                        if c.is_ascii_whitespace() {
                            break;
                        }
                        value.push(c);
                        chars.next();
                    }
                }
            }
        }
        attrs.insert(name, decode_entities(&value));
    }

    (tag, attrs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_elements_attrs_and_entities() {
        let dom = parse_html(
            "<!doctype html><div id='hero' class='box lead'><h1>Emoo &amp; Rust</h1><img src='a.png'><p>Hello</p></div>",
        );
        let hero = dom.get_element_by_id("hero").expect("hero node");
        assert!(dom.get(hero).unwrap().has_class("lead"));
        assert!(dom.extract_text(hero).contains("Emoo & Rust"));
    }
}
