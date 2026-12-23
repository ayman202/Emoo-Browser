use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationRequest {
    pub source_lang: Option<String>,
    pub target_lang: String,
    pub segments: Vec<String>,
}

pub fn is_rtl_language(code: &str) -> bool {
    matches!(
        code.split('-').next().unwrap_or("").to_ascii_lowercase().as_str(),
        "ar" | "he" | "fa" | "ur"
    )
}
