/// واجهة التوافق الهجين تفصل واجهة Emoo ودرع الخصوصية والمترجم عن محرك العرض
/// لاختيار المحرك الأنسب تلقائياً لكل موقع دون التنازل عن الأمان أو السرعة.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderBackendKind {
    /// محرك Emoo المستقل المبني من الصفر (أقل استهلاك للذاكرة والبطارية)
    EmooNative,
    /// محرك Servo المستقل المفتوح المصدر والمكتوب بلغة Rust بالكامل
    ServoRust,
    /// محوّل التوافق الكامل (DRM / Widevine / WebRTC / تسجيل دخول المواقع الثقيلة)
    UniversalCompat,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SiteRequirements {
    pub requires_full_es_next: bool,
    pub requires_webgl_or_webgpu: bool,
    pub requires_webrtc: bool,
    pub requires_drm_widevine: bool,
    pub has_protected_login: bool,
}

#[derive(Debug, Clone)]
pub struct BackendCapabilities {
    pub html5_full: bool,
    pub css_grid_and_animations: bool,
    pub es_next_javascript: bool,
    pub web_assembly: bool,
    pub webgl_webgpu: bool,
    pub webrtc_and_drm: bool,
    pub memory_footprint_mb: u32,
}

pub fn capabilities(kind: RenderBackendKind) -> BackendCapabilities {
    match kind {
        RenderBackendKind::EmooNative => BackendCapabilities {
            html5_full: false,
            css_grid_and_animations: false,
            es_next_javascript: false,
            web_assembly: true,
            webgl_webgpu: false,
            webrtc_and_drm: false,
            memory_footprint_mb: 25,
        },
        RenderBackendKind::ServoRust => BackendCapabilities {
            html5_full: true,
            css_grid_and_animations: true,
            es_next_javascript: true,
            web_assembly: true,
            webgl_webgpu: true,
            webrtc_and_drm: false,
            memory_footprint_mb: 110,
        },
        RenderBackendKind::UniversalCompat => BackendCapabilities {
            html5_full: true,
            css_grid_and_animations: true,
            es_next_javascript: true,
            web_assembly: true,
            webgl_webgpu: true,
            webrtc_and_drm: true,
            memory_footprint_mb: 240,
        },
    }
}

#[derive(Debug, Clone)]
pub struct RoutingDecision {
    pub backend: RenderBackendKind,
    pub reason: &'static str,
}

const UNIVERSAL_DOMAINS: &[&str] = &[
    "netflix.com",
    "spotify.com",
    "facebook.com",
    "instagram.com",
    "youtube.com",
    "whatsapp.com",
    "discord.com",
    "figma.com",
    "docs.google.com",
    "mail.google.com",
    "accounts.google.com",
];

/// موجّه المحركات التلقائي: يختار أقل محرك استهلاكاً للذاكرة يحقق كامل متطلبات الموقع
pub struct EngineRouter {
    pub allow_servo: bool,
    pub allow_universal_compat: bool,
}

impl Default for EngineRouter {
    fn default() -> Self {
        Self {
            allow_servo: true,
            allow_universal_compat: true,
        }
    }
}

impl EngineRouter {
    pub fn route(&self, host: &str, req: SiteRequirements) -> RoutingDecision {
        let lower = host.trim().to_ascii_lowercase();
        let needs_universal = req.requires_drm_widevine
            || req.requires_webrtc
            || req.has_protected_login
            || UNIVERSAL_DOMAINS
                .iter()
                .any(|d| lower == *d || lower.ends_with(&format!(".{d}")));

        if needs_universal && self.allow_universal_compat {
            return RoutingDecision {
                backend: RenderBackendKind::UniversalCompat,
                reason: "يتطلب الموقع DRM/WebRTC أو جلسة تسجيل دخول محمية",
            };
        }

        if (req.requires_full_es_next || req.requires_webgl_or_webgpu || needs_universal)
            && self.allow_servo
        {
            return RoutingDecision {
                backend: RenderBackendKind::ServoRust,
                reason: "موقع تفاعلي حديث يُشغّل عبر محرك ServoRust المستقل",
            };
        }

        RoutingDecision {
            backend: RenderBackendKind::EmooNative,
            reason: "صفحة خفيفة مناسبة لمحرك EmooNative السريع وقليل الاستهلاك",
        }
    }

    /// توليد ترويسات User-Agent وClient Hints المتوافقة مع المواقع الحديثة
    pub fn client_hints(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            (
                "Sec-CH-UA",
                "\"Emoo Browser\";v=\"7\", \"Not(A:Brand\";v=\"99\"",
            ),
            ("Sec-CH-UA-Mobile", "?0"),
            ("Sec-CH-UA-Platform", "\"Desktop\""),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_heavy_sites_to_compat_and_docs_to_native() {
        let router = EngineRouter::default();
        assert_eq!(
            router.route("example.com", SiteRequirements::default()).backend,
            RenderBackendKind::EmooNative
        );
        assert_eq!(
            router.route("netflix.com", SiteRequirements::default()).backend,
            RenderBackendKind::UniversalCompat
        );
        assert_eq!(
            router
                .route(
                    "app.example",
                    SiteRequirements {
                        requires_full_es_next: true,
                        ..Default::default()
                    },
                )
                .backend,
            RenderBackendKind::ServoRust
        );
    }
}
