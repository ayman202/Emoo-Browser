/// فحص سلامة السكربتات الخارجية عبر معيار Subresource Integrity (SRI)
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegrityAlgo {
    Sha256,
    Sha384,
    Sha512,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SriExpectation {
    pub algo: IntegrityAlgo,
    pub digest_b64: String,
}

pub fn parse_sri_header(attr: &str) -> Option<SriExpectation> {
    let token = attr.split_whitespace().next()?;
    let (algo_raw, digest) = token.split_once('-')?;
    let algo = match algo_raw.to_ascii_lowercase().as_str() {
        "sha256" => IntegrityAlgo::Sha256,
        "sha384" => IntegrityAlgo::Sha384,
        "sha512" => IntegrityAlgo::Sha512,
        _ => return None,
    };
    if digest.len() < 16 {
        return None;
    }
    Some(SriExpectation {
        algo,
        digest_b64: digest.to_owned(),
    })
}

/// مقارنة ثابتة الزمن لمنع هجمات قياس التوقيت (Constant-Time Comparison)
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityPolicyState {
    pub hsts_enabled: bool,
    pub block_mixed_content: bool,
    pub referrer_policy: &'static str,
}

impl Default for SecurityPolicyState {
    fn default() -> Self {
        Self {
            hsts_enabled: true,
            block_mixed_content: true,
            referrer_policy: "strict-origin-when-cross-origin",
        }
    }
}

pub fn is_mixed_content(page_origin: &str, resource_url: &str) -> bool {
    page_origin.starts_with("https://") && resource_url.starts_with("http://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sri_and_blocks_mixed_content() {
        let sri = parse_sri_header("sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=").unwrap();
        assert_eq!(sri.algo, IntegrityAlgo::Sha256);
        assert!(is_mixed_content("https://example.com", "http://cdn.example.com/a.js"));
        assert!(!is_mixed_content("https://example.com", "https://cdn.example.com/a.js"));
        assert!(constant_time_eq(b"emoo-token", b"emoo-token"));
        assert!(!constant_time_eq(b"emoo-token", b"emoo-other"));
    }
}
