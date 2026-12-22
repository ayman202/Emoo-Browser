use aho_corasick::{AhoCorasick, AhoCorasickBuilder};
use rustc_hash::FxHashSet;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShieldLevel {
    Standard,
    Aggressive,
    Strict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockReason {
    Advertising,
    Tracker,
    CustomRule,
    ThirdPartyScript,
}

#[derive(Debug, Clone)]
pub struct ShieldVerdict {
    pub blocked: bool,
    pub reason: Option<BlockReason>,
    pub matched_rule: Option<String>,
}

const TRACKING_QUERY_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "fbclid",
    "gclid",
    "msclkid",
    "yclid",
    "mc_eid",
    "igshid",
];

/// درع حماية الخصوصية وحظر الإعلانات مع دعم قواعد EasyList وتنظيف الروابط
pub struct EmooShield {
    level: ShieldLevel,
    matcher: AhoCorasick,
    patterns: Vec<(String, BlockReason)>,
    allowlist: FxHashSet<String>,
    custom_domains: FxHashSet<String>,
    cosmetic_selectors: Vec<String>,
    blocked_counter: AtomicU64,
    params_stripped: AtomicU64,
}

impl EmooShield {
    pub fn with_defaults(level: ShieldLevel) -> Self {
        let rules = vec![
            ("doubleclick.net", BlockReason::Advertising),
            ("googlesyndication.com", BlockReason::Advertising),
            ("googleadservices.com", BlockReason::Advertising),
            ("adnxs.com", BlockReason::Advertising),
            ("taboola.com", BlockReason::Advertising),
            ("outbrain.com", BlockReason::Advertising),
            ("criteo.com", BlockReason::Advertising),
            ("google-analytics.com", BlockReason::Tracker),
            ("googletagmanager.com", BlockReason::Tracker),
            ("connect.facebook.net", BlockReason::Tracker),
            ("facebook.com/tr", BlockReason::Tracker),
            ("hotjar.com", BlockReason::Tracker),
            ("clarity.ms", BlockReason::Tracker),
            ("mixpanel.com", BlockReason::Tracker),
            ("segment.io", BlockReason::Tracker),
            ("sentry.io", BlockReason::Tracker),
        ];
        let mut shield = Self::build(level, rules);
        shield.cosmetic_selectors = vec![
            ".ad-banner".to_owned(),
            ".ad-slot".to_owned(),
            ".sponsored-content".to_owned(),
            ".cookie-banner".to_owned(),
            "#popup-ad".to_owned(),
        ];
        shield
    }

    pub fn build(level: ShieldLevel, rules: Vec<(&str, BlockReason)>) -> Self {
        let patterns: Vec<(String, BlockReason)> = rules
            .into_iter()
            .map(|(p, r)| (p.to_ascii_lowercase(), r))
            .collect();
        let matcher = AhoCorasickBuilder::new()
            .ascii_case_insensitive(true)
            .build(patterns.iter().map(|(p, _)| p.as_str()))
            .expect("valid shield rules");

        Self {
            level,
            matcher,
            patterns,
            allowlist: FxHashSet::default(),
            custom_domains: FxHashSet::default(),
            cosmetic_selectors: Vec::new(),
            blocked_counter: AtomicU64::new(0),
            params_stripped: AtomicU64::new(0),
        }
    }

    /// تحميل قواعد مبسطة بصيغة EasyList (||domain^ ، @@domain ، ##.selector)
    pub fn load_filter_list(&mut self, list_text: &str) {
        for raw_line in list_text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('!') || line.starts_with('[') {
                continue;
            }
            if let Some(sel) = line.strip_prefix("##") {
                if !sel.is_empty() {
                    self.cosmetic_selectors.push(sel.to_owned());
                }
            } else if let Some(allow) = line.strip_prefix("@@||") {
                let clean = allow.trim_end_matches('^').to_ascii_lowercase();
                if !clean.is_empty() {
                    self.allowlist.insert(clean);
                }
            } else if let Some(block) = line.strip_prefix("||") {
                let clean = block.trim_end_matches('^').to_ascii_lowercase();
                if !clean.is_empty() {
                    self.custom_domains.insert(clean);
                }
            }
        }
    }

    /// إزالة معلمات التتبع من الروابط قبل إرسال الطلب للشبكة
    pub fn strip_tracking_params(&self, url: &str) -> String {
        let Some((base, query)) = url.split_once('?') else {
            return url.to_owned();
        };
        let (query_part, fragment) = match query.split_once('#') {
            Some((q, f)) => (q, Some(f)),
            None => (query, None),
        };
        let mut kept = Vec::new();
        for pair in query_part.split('&') {
            if pair.is_empty() {
                continue;
            }
            let key = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
            if TRACKING_QUERY_PARAMS.contains(&key.as_str()) {
                self.params_stripped.fetch_add(1, Ordering::Relaxed);
            } else {
                kept.push(pair);
            }
        }
        let mut out = if kept.is_empty() {
            base.to_owned()
        } else {
            format!("{base}?{}", kept.join("&"))
        };
        if let Some(frag) = fragment {
            out.push('#');
            out.push_str(frag);
        }
        out
    }

    pub fn cosmetic_selectors(&self) -> &[String] {
        &self.cosmetic_selectors
    }

    pub fn inspect_request(&self, url: &str, is_script: bool, is_third_party: bool) -> ShieldVerdict {
        let lower = url.to_ascii_lowercase();

        for allowed in &self.allowlist {
            if lower.contains(allowed) {
                return ShieldVerdict {
                    blocked: false,
                    reason: None,
                    matched_rule: Some(format!("allow:{allowed}")),
                };
            }
        }

        for domain in &self.custom_domains {
            if lower.contains(domain) {
                self.blocked_counter.fetch_add(1, Ordering::Relaxed);
                return ShieldVerdict {
                    blocked: true,
                    reason: Some(BlockReason::CustomRule),
                    matched_rule: Some(domain.clone()),
                };
            }
        }

        if let Some(mat) = self.matcher.find(&lower) {
            let (ref rule, ref reason) = self.patterns[mat.pattern().as_usize()];
            self.blocked_counter.fetch_add(1, Ordering::Relaxed);
            return ShieldVerdict {
                blocked: true,
                reason: Some(reason.clone()),
                matched_rule: Some(rule.clone()),
            };
        }

        if self.level == ShieldLevel::Strict && is_script && is_third_party {
            self.blocked_counter.fetch_add(1, Ordering::Relaxed);
            return ShieldVerdict {
                blocked: true,
                reason: Some(BlockReason::ThirdPartyScript),
                matched_rule: Some("strict-third-party-script".to_owned()),
            };
        }

        ShieldVerdict {
            blocked: false,
            reason: None,
            matched_rule: None,
        }
    }

    pub fn blocked_total(&self) -> u64 {
        self.blocked_counter.load(Ordering::Relaxed)
    }

    pub fn stripped_params_total(&self) -> u64 {
        self.params_stripped.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_utm_and_fbclid() {
        let shield = EmooShield::with_defaults(ShieldLevel::Aggressive);
        let cleaned = shield.strip_tracking_params(
            "https://example.com/news?id=42&utm_source=fb&fbclid=abc123#top",
        );
        assert_eq!(cleaned, "https://example.com/news?id=42#top");
        assert_eq!(shield.stripped_params_total(), 2);
    }

    #[test]
    fn supports_easylist_and_allowlist() {
        let mut shield = EmooShield::with_defaults(ShieldLevel::Aggressive);
        shield.load_filter_list("||evil-ads.test^
@@||trusted.doubleclick.net^
##.promo-box
");
        assert!(shield.inspect_request("https://evil-ads.test/b.js", true, true).blocked);
        assert!(!shield.inspect_request("https://trusted.doubleclick.net/ok", false, true).blocked);
        assert!(shield.cosmetic_selectors().iter().any(|s| s == ".promo-box"));
    }
}
