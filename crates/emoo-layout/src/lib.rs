use emoo_css::{ComputedStyle, CssRule, DisplayMode, UniversalDarkTransform, resolve_style};
use emoo_html::{ArenaDom, NodeId, NodeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WritingDirection {
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone)]
pub struct LayoutBox {
    pub node_id: NodeId,
    pub tag: String,
    pub rect: Rect,
    pub style: ComputedStyle,
    pub text_preview: Option<String>,
    pub children: Vec<LayoutBox>,
}

/// بناء شجرة التخطيط الكاملة: Block + Flex + CSS Grid متعدد الصفوف
pub fn build_layout_tree(
    dom: &ArenaDom,
    node_id: NodeId,
    rules: &[CssRule],
    dark: &UniversalDarkTransform,
    available_width: f32,
    cursor_x: f32,
    cursor_y: f32,
) -> Option<LayoutBox> {
    let node = dom.get(node_id)?;
    let (tag, style) = match &node.kind {
        NodeKind::Document => ("document".to_owned(), dark.apply(ComputedStyle::default())),
        NodeKind::Element { tag, .. } => {
            let st = resolve_style(node, rules, dark);
            if st.display == DisplayMode::None {
                return None;
            }
            (tag.clone(), st)
        }
        NodeKind::Text(_) => return None,
    };

    let pad = style.padding;
    let gap = style.gap;
    let inner_width = (available_width - pad * 2.0).max(0.0);
    let mut child_boxes = Vec::new();
    let mut y = cursor_y + pad;

    let element_children: Vec<NodeId> = node
        .children
        .iter()
        .copied()
        .filter(|&cid| matches!(dom.get(cid).map(|n| &n.kind), Some(NodeKind::Element { .. })))
        .collect();

    if (style.display == DisplayMode::Flex || style.display == DisplayMode::Grid)
        && !element_children.is_empty()
    {
        let cols = if style.display == DisplayMode::Grid {
            (style.grid_columns as usize).max(1)
        } else {
            element_children.len().max(1)
        };
        let col_w = ((inner_width - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0);
        let mut row_max_h = 0.0_f32;

        for (idx, cid) in element_children.into_iter().enumerate() {
            let col = idx % cols;
            if col == 0 && idx > 0 {
                y += row_max_h + gap;
                row_max_h = 0.0;
            }
            let x = cursor_x + pad + col as f32 * (col_w + gap);
            if let Some(child) = build_layout_tree(dom, cid, rules, dark, col_w, x, y) {
                row_max_h = row_max_h.max(child.rect.height);
                child_boxes.push(child);
            }
        }
        y += row_max_h;
    } else {
        for cid in element_children {
            if let Some(child) = build_layout_tree(dom, cid, rules, dark, inner_width, cursor_x + pad, y) {
                y += child.rect.height + child.style.margin_bottom;
                child_boxes.push(child);
            }
        }
    }

    let direct_text: String = node
        .children
        .iter()
        .filter_map(|&cid| match &dom.get(cid)?.kind {
            NodeKind::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ");

    let text_height = if direct_text.is_empty() {
        0.0
    } else {
        let chars_per_line = (inner_width / (style.font_size * 0.52)).max(12.0) as usize;
        let lines = (direct_text.chars().count() / chars_per_line) + 1;
        lines as f32 * (style.font_size * 1.55)
    };

    let height = (y - cursor_y) + text_height + pad;
    Some(LayoutBox {
        node_id,
        tag,
        rect: Rect {
            x: cursor_x,
            y: cursor_y,
            width: available_width,
            height: height.max(style.font_size + pad * 2.0),
        },
        style,
        text_preview: if direct_text.is_empty() { None } else { Some(direct_text) },
        children: child_boxes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use emoo_css::parse_stylesheet;
    use emoo_html::parse_html;

    #[test]
    fn lays_out_multi_row_css_grid() {
        let dom = parse_html("<section class='g'><div>1</div><div>2</div><div>3</div></section>");
        let rules = parse_stylesheet(".g { display: grid; grid-template-columns: repeat(2, 1fr); gap: 10px; }");
        let root = build_layout_tree(&dom, dom.root(), &rules, &UniversalDarkTransform::default(), 600.0, 0.0, 0.0).unwrap();
        let grid = &root.children[0];
        assert_eq!(grid.children.len(), 3);
        // العنصر الثالث يجب أن ينتقل للصف الثاني
        assert!(grid.children[2].rect.y > grid.children[0].rect.y);
    }
}
