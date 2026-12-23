#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPermissionKind {
    Camera,
    Microphone,
    ScreenShare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IcePrivacyPolicy {
    /// السماح الكامل (أقل خصوصية)
    Default,
    /// منع تسريب عنوان IP المحلي عبر UDP بدون وسيط
    DisableNonProxiedUdp,
}

#[derive(Debug, Clone)]
pub struct RtcOriginPolicy {
    pub origin: String,
    pub allow_camera: bool,
    pub allow_microphone: bool,
    pub allow_screen_share: bool,
    pub ice_policy: IcePrivacyPolicy,
}

impl RtcOriginPolicy {
    pub fn strict_default(origin: &str) -> Self {
        Self {
            origin: origin.to_ascii_lowercase(),
            allow_camera: false,
            allow_microphone: false,
            allow_screen_share: false,
            ice_policy: IcePrivacyPolicy::DisableNonProxiedUdp,
        }
    }

    pub fn can_access(&self, kind: MediaPermissionKind, is_https: bool) -> bool {
        if !is_https {
            return false; // يُمنع طلب الكاميرا أو الميكروفون عبر HTTP غير المشفر
        }
        match kind {
            MediaPermissionKind::Camera => self.allow_camera,
            MediaPermissionKind::Microphone => self.allow_microphone,
            MediaPermissionKind::ScreenShare => self.allow_screen_share,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_media_on_http_and_defaults_to_strict_udp_privacy() {
        let mut policy = RtcOriginPolicy::strict_default("https://meet.example");
        assert_eq!(policy.ice_policy, IcePrivacyPolicy::DisableNonProxiedUdp);
        assert!(!policy.can_access(MediaPermissionKind::Camera, true));
        policy.allow_camera = true;
        assert!(policy.can_access(MediaPermissionKind::Camera, true));
        assert!(!policy.can_access(MediaPermissionKind::Camera, false));
    }
}
