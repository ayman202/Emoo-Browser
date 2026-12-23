use emoo_css::{UniversalDarkTransform, parse_stylesheet};
use emoo_gpu::{DisplayCommand, build_display_list};
use emoo_html::parse_html;
use emoo_layout::build_layout_tree;
use emoo_shield::EmooShield;

pub struct RenderOutput {
    pub dom_nodes: usize,
    pub css_rules: usize,
    pub display_commands: Vec<DisplayCommand>,
}

/// تشغيل دورة المحرك المستقل كاملة من HTML الخام حتى أوامر الرسم على الشاشة
pub fn render_document(
    html: &str,
    shield: &EmooShield,
    dark_mode: bool,
    viewport_width: f32,
    viewport_height: f32,
) -> RenderOutput {
    let dom = parse_html(html);

    // حقن قواعد الحظر التجميلي من درع الخصوصية مباشرة داخل CSS
    let mut combined_css = dom.collect_inline_styles();
    for sel in shield.cosmetic_selectors() {
        combined_css.push_str(&format!("{sel} {{ display: none; }}
"));
    }

    let rules = parse_stylesheet(&combined_css);
    let dark = UniversalDarkTransform {
        enabled: dark_mode,
        ..Default::default()
    };

    let display_commands = build_layout_tree(
        &dom,
        dom.root(),
        &rules,
        &dark,
        viewport_width,
        0.0,
        0.0,
    )
    .map(|layout| build_display_list(&layout, viewport_height, 0.0))
    .unwrap_or_default();

    RenderOutput {
        dom_nodes: dom.node_count(),
        css_rules: rules.len(),
        display_commands,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use emoo_shield::ShieldLevel;

    #[test]
    fn renders_page_and_strips_ad_banner_via_cosmetic_rules() {
        let html = "<html><head><style>h1 { font-size: 32px; color: #111111; }</style></head><body><h1>Emoo</h1><div class='ad-banner'>BUY NOW</div></body></html>";
        let shield = EmooShield::with_defaults(ShieldLevel::Aggressive);
        let out = render_document(html, &shield, true, 1280.0, 720.0);
        assert!(out.dom_nodes > 5);
        assert!(out.css_rules >= 4);
        assert!(!out.display_commands.is_empty());
        let has_ad_text = out.display_commands.iter().any(|cmd| match cmd {
            DisplayCommand::DrawText { run, .. } => run.text.contains("BUY NOW"),
            _ => false,
        });
        assert!(!has_ad_text);
    }
}
