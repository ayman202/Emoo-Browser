use rustc_hash::FxHashMap;

#[derive(Debug, Clone)]
pub struct OriginQuota {
    pub max_bytes: usize,
}

impl Default for OriginQuota {
    fn default() -> Self {
        Self { max_bytes: 5 * 1024 * 1024 } // 5 MiB per origin (standard)
    }
}

/// مخزن localStorage / sessionStorage معزول تماماً بين النطاقات
pub struct WebStorage {
    quota: OriginQuota,
    origins: FxHashMap<String, FxHashMap<String, String>>,
}

impl WebStorage {
    pub fn new(quota: OriginQuota) -> Self {
        Self {
            quota,
            origins: FxHashMap::default(),
        }
    }

    pub fn set_item(&mut self, origin: &str, key: &str, value: &str) -> Result<(), String> {
        let map = self.origins.entry(origin.to_ascii_lowercase()).or_default();
        let current_bytes: usize = map.iter().map(|(k, v)| k.len() + v.len()).sum();
        let delta = key.len() + value.len();
        if current_bytes + delta > self.quota.max_bytes {
            return Err("تم تجاوز الحد الأقصى لمساحة التخزين لهذا الموقع (5 MB).".to_owned());
        }
        map.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    pub fn get_item(&self, origin: &str, key: &str) -> Option<&str> {
        self.origins
            .get(&origin.to_ascii_lowercase())
            .and_then(|m| m.get(key))
            .map(String::as_str)
    }

    pub fn remove_item(&mut self, origin: &str, key: &str) {
        if let Some(m) = self.origins.get_mut(&origin.to_ascii_lowercase()) {
            m.remove(key);
        }
    }

    pub fn clear_origin(&mut self, origin: &str) {
        self.origins.remove(&origin.to_ascii_lowercase());
    }
}

/// التحقق الأساسي من سياسة Same-Origin وCORS لحماية بيانات المستخدم
pub fn allow_cors_request(
    request_origin: &str,
    target_origin: &str,
    allow_origin_header: Option<&str>,
) -> bool {
    if request_origin.eq_ignore_ascii_case(target_origin) {
        return true;
    }
    match allow_origin_header.map(str::trim) {
        Some("*") => true,
        Some(allowed) => allowed.eq_ignore_ascii_case(request_origin),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolates_origins_and_checks_cors() {
        let mut store = WebStorage::new(OriginQuota::default());
        store.set_item("https://a.com", "theme", "dark").unwrap();
        assert_eq!(store.get_item("https://a.com", "theme"), Some("dark"));
        assert_eq!(store.get_item("https://b.com", "theme"), None);
        assert!(allow_cors_request("https://a.com", "https://a.com", None));
        assert!(!allow_cors_request("https://a.com", "https://b.com", None));
        assert!(allow_cors_request("https://a.com", "https://b.com", Some("https://a.com")));
    }
}
