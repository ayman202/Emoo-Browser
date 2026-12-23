use emoo_gpu::{FramePacer, PowerProfile};
use emoo_js::EmooJsRuntime;
use emoo_net::{EmooHttpClient, NetworkPolicy};
use emoo_pipeline::render_document;
use emoo_shield::{EmooShield, ShieldLevel};

pub struct TabState {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub hibernated: bool,
}

pub struct EmooBrowserApp {
    pub tabs: Vec<TabState>,
    pub shield: EmooShield,
    pub network: EmooHttpClient,
    pub frame_pacer: FramePacer,
}

impl EmooBrowserApp {
    pub fn bootstrap() -> Self {
        Self {
            tabs: vec![TabState {
                id: 1,
                title: "صفحة جديدة".to_owned(),
                url: "emoo://newtab".to_owned(),
                hibernated: false,
            }],
            shield: EmooShield::with_defaults(ShieldLevel::Aggressive),
            network: EmooHttpClient::new(NetworkPolicy::default()),
            frame_pacer: FramePacer::for_profile(PowerProfile::Balanced),
        }
    }

    pub fn hibernate_background_tabs(&mut self, active_tab_id: u64) {
        for tab in &mut self.tabs {
            if tab.id != active_tab_id {
                tab.hibernated = true;
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let app = EmooBrowserApp::bootstrap();
    let sample_html = "<html><head><style>body { background: #ffffff; color: #111111; }</style></head><body><h1>Emoo Browser v1.0.0</h1><p>Standalone Rust engine pipeline running.</p><div class='ad-banner'>Blocked Ad</div></body></html>";
    let rendered = render_document(sample_html, &app.shield, true, 1280.0, 720.0);

    let mut js = EmooJsRuntime::new(256);
    let js_check = js.eval_script("const fast = 1; fast + 1").ok();

    println!(
        "Emoo Browser v1.0.0 | DOM nodes: {} | CSS rules: {} | Draw commands: {} | JS check: {:?} | Frame budget: {:.1}ms",
        rendered.dom_nodes,
        rendered.css_rules,
        rendered.display_commands.len(),
        js_check,
        app.frame_pacer.frame_budget_ms()
    );
}
