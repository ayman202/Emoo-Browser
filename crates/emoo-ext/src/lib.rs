use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Permission {
    NetworkBlock,
    DeclarativeNetRequest,
    DomReadOnly,
    StyleInject,
    TranslateBridge,
    ClipboardWrite,
    Storage,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum DnrAction {
    Block,
    Allow,
    StripQuery,
}

/// قاعدة حظر أو سماح متوافقة مع نموذج Chrome Manifest V3 (declarativeNetRequest)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeclarativeRule {
    pub id: u32,
    pub priority: u32,
    pub url_filter: String,
    pub action: DnrAction,
}

impl DeclarativeRule {
    pub fn matches(&self, url: &str) -> bool {
        let needle = self.url_filter.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return false;
        }
        url.to_ascii_lowercase().contains(&needle)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub manifest_version: u8,
    pub id: String,
    pub name: String,
    pub version: String,
    pub wasm_entry: String,
    pub permissions: Vec<Permission>,
    pub rules: Vec<DeclarativeRule>,
}

pub fn validate_manifest(manifest: &ExtensionManifest) -> Result<(), String> {
    if manifest.manifest_version != 3 {
        return Err("يُدعم فقط Manifest V3 لحماية الأمان والذاكرة".to_owned());
    }
    if manifest.id.trim().is_empty() {
        return Err("معرف الإضافة مطلوب".to_owned());
    }
    if !manifest.wasm_entry.ends_with(".wasm") {
        return Err("يجب أن يكون ملف الإضافة بصيغة WebAssembly (.wasm)".to_owned());
    }
    Ok(())
}

/// تقييم قواعد declarativeNetRequest حسب الأولوية الأعلى
pub fn evaluate_dnr_rules(rules: &[DeclarativeRule], url: &str) -> Option<DnrAction> {
    rules
        .iter()
        .filter(|r| r.matches(url))
        .max_by_key(|r| r.priority)
        .map(|r| r.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_mv3_and_prioritizes_allow_over_block() {
        let rules = vec![
            DeclarativeRule {
                id: 1,
                priority: 1,
                url_filter: "ads.example".to_owned(),
                action: DnrAction::Block,
            },
            DeclarativeRule {
                id: 2,
                priority: 5,
                url_filter: "ads.example/safe".to_owned(),
                action: DnrAction::Allow,
            },
        ];
        assert_eq!(evaluate_dnr_rules(&rules, "https://ads.example/banner.js"), Some(DnrAction::Block));
        assert_eq!(evaluate_dnr_rules(&rules, "https://ads.example/safe/img.png"), Some(DnrAction::Allow));

        let manifest = ExtensionManifest {
            manifest_version: 3,
            id: "emoo-shield".to_owned(),
            name: "Emoo Shield".to_owned(),
            version: "1.0.0".to_owned(),
            wasm_entry: "shield.wasm".to_owned(),
            permissions: vec![Permission::DeclarativeNetRequest],
            rules,
        };
        assert!(validate_manifest(&manifest).is_ok());
    }
}
