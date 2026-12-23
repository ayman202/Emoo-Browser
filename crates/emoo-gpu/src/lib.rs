use emoo_css::Rgb;
use emoo_layout::{LayoutBox, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerProfile {
    Performance,
    Balanced,
    BatterySaver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuPowerPreference {
    HighPerformance,
    LowPower,
}

/// إعدادات مهيّئ wgpu الجاهزة للربط مع Vulkan / Metal / DirectX 12 / OpenGL
#[derive(Debug, Clone)]
pub struct WgpuBackendConfig {
    pub backends: Vec<&'static str>,
    pub power_preference: GpuPowerPreference,
    pub vsync: bool,
    pub max_texture_dimension: u32,
}

impl WgpuBackendConfig {
    pub fn for_profile(profile: PowerProfile) -> Self {
        match profile {
            PowerProfile::Performance => Self {
                backends: vec!["Vulkan", "Metal", "DX12", "GL"],
                power_preference: GpuPowerPreference::HighPerformance,
                vsync: false,
                max_texture_dimension: 8192,
            },
            PowerProfile::Balanced => Self {
                backends: vec!["Vulkan", "Metal", "DX12", "GL"],
                power_preference: GpuPowerPreference::LowPower,
                vsync: true,
                max_texture_dimension: 4096,
            },
            PowerProfile::BatterySaver => Self {
                backends: vec!["Vulkan", "Metal", "DX12", "GL"],
                power_preference: GpuPowerPreference::LowPower,
                vsync: true,
                max_texture_dimension: 2048,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FramePacer {
    pub profile: PowerProfile,
    pub target_fps: u32,
    pub idle_suspend_after_secs: u64,
}

impl FramePacer {
    pub fn for_profile(profile: PowerProfile) -> Self {
        match profile {
            PowerProfile::Performance => Self {
                profile,
                target_fps: 120,
                idle_suspend_after_secs: 300,
            },
            PowerProfile::Balanced => Self {
                profile,
                target_fps: 60,
                idle_suspend_after_secs: 90,
            },
            PowerProfile::BatterySaver => Self {
                profile,
                target_fps: 30,
                idle_suspend_after_secs: 20,
            },
        }
    }

    pub fn frame_budget_ms(&self) -> f32 {
        1000.0 / self.target_fps.max(1) as f32
    }
}

/// خطة تشكيل النصوص الجاهزة للتمرير إلى cosmic-text / HarfBuzz مع دعم العربية RTL
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRunPlan {
    pub text: String,
    pub is_rtl: bool,
    pub font_size: f32,
    pub font_stack: Vec<&'static str>,
}

pub fn plan_text_run(text: &str, font_size: f32) -> GlyphRunPlan {
    let is_rtl = text.chars().any(|c| {
        matches!(c, '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' | '\u{08A0}'..='\u{08FF}')
    });
    let font_stack = if is_rtl {
        vec!["IBM Plex Sans Arabic", "Noto Sans Arabic", "Tahoma", "sans-serif"]
    } else {
        vec!["IBM Plex Sans", "Inter", "Noto Sans", "sans-serif"]
    };
    GlyphRunPlan {
        text: text.to_owned(),
        is_rtl,
        font_size,
        font_stack,
    }
}

#[derive(Debug, Clone)]
pub enum DisplayCommand {
    PushClip { rect: Rect },
    PopClip,
    FillRect { rect: Rect, color: Rgb, opacity: f32 },
    DrawBorder { rect: Rect, width: f32, color: Rgb },
    DrawText { rect: Rect, run: GlyphRunPlan, color: Rgb },
}

/// تتبّع المناطق المتغيّرة فقط (Dirty Rects) لتجنّب إعادة رسم الشاشة كاملة
pub fn merge_dirty_rects(rects: &[Rect]) -> Option<Rect> {
    let first = rects.first()?;
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.x + first.width;
    let mut max_y = first.y + first.height;
    for r in &rects[1..] {
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
        max_x = max_x.max(r.x + r.width);
        max_y = max_y.max(r.y + r.height);
    }
    Some(Rect {
        x: min_x,
        y: min_y,
        width: (max_x - min_x).max(0.0),
        height: (max_y - min_y).max(0.0),
    })
}

/// تحويل شجرة Layout إلى Display List مع Viewport Culling وClip Layers
pub fn build_display_list(
    layout: &LayoutBox,
    viewport_height: f32,
    scroll_y: f32,
) -> Vec<DisplayCommand> {
    let mut cmds = Vec::new();
    emit_box(layout, viewport_height, scroll_y, &mut cmds);
    cmds
}

fn emit_box(
    b: &LayoutBox,
    viewport_height: f32,
    scroll_y: f32,
    cmds: &mut Vec<DisplayCommand>,
) {
    let top = b.rect.y - scroll_y;
    let bottom = top + b.rect.height;
    if bottom < 0.0 || top > viewport_height {
        return;
    }

    let visible_rect = Rect {
        x: b.rect.x,
        y: top,
        width: b.rect.width,
        height: b.rect.height,
    };

    let should_clip = !b.children.is_empty() && b.tag != "document";
    if should_clip {
        cmds.push(DisplayCommand::PushClip { rect: visible_rect });
    }

    cmds.push(DisplayCommand::FillRect {
        rect: visible_rect,
        color: b.style.background,
        opacity: 1.0,
    });

    if let Some(ref text) = b.text_preview {
        cmds.push(DisplayCommand::DrawText {
            rect: visible_rect,
            run: plan_text_run(text, b.style.font_size),
            color: b.style.color,
        });
    }

    for child in &b.children {
        emit_box(child, viewport_height, scroll_y, cmds);
    }

    if should_clip {
        cmds.push(DisplayCommand::PopClip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_arabic_rtl_font_stack_and_dirty_rects() {
        let ar = plan_text_run("متصفح إيمو السريع", 16.0);
        assert!(ar.is_rtl);
        assert_eq!(ar.font_stack[0], "IBM Plex Sans Arabic");

        let en = plan_text_run("Fast Rust Engine", 16.0);
        assert!(!en.is_rtl);

        let merged = merge_dirty_rects(&[
            Rect { x: 10.0, y: 20.0, width: 50.0, height: 30.0 },
            Rect { x: 40.0, y: 10.0, width: 60.0, height: 80.0 },
        ])
        .unwrap();
        assert_eq!(merged.x, 10.0);
        assert_eq!(merged.y, 10.0);
        assert_eq!(merged.width, 90.0);
        assert_eq!(merged.height, 80.0);

        let battery_cfg = WgpuBackendConfig::for_profile(PowerProfile::BatterySaver);
        assert_eq!(battery_cfg.power_preference, GpuPowerPreference::LowPower);
    }
}
