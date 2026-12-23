use rustc_hash::FxHashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

#[derive(Debug, Clone)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
}

/// مخزن جلسات معزول يمنع تتبع المستخدم عبر المواقع المختلفة (First-Party Partitioning)
#[derive(Debug, Default)]
pub struct PartitionedCookieJar {
    /// المفتاح هو (النطاق الأعلى للموقع الحالي، نطاق الكوكي)
    partitions: FxHashMap<(String, String), Vec<Cookie>>,
}

impl PartitionedCookieJar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_cookie(&mut self, top_level_site: &str, cookie: Cookie, is_https: bool) {
        if cookie.secure && !is_https {
            return;
        }
        // حظر ملفات تعريف الارتباط عبر المواقع ما لم تكن مشروعة ومشفرة
        if cookie.same_site == SameSite::None && !cookie.secure {
            return;
        }
        let key = (
            top_level_site.to_ascii_lowercase(),
            cookie.domain.to_ascii_lowercase(),
        );
        let list = self.partitions.entry(key).or_default();
        if let Some(existing) = list.iter_mut().find(|c| c.name == cookie.name && c.path == cookie.path) {
            existing.value = cookie.value;
        } else {
            list.push(cookie);
        }
    }

    pub fn cookies_for(&self, top_level_site: &str, target_domain: &str, is_https: bool) -> Vec<&Cookie> {
        let key = (
            top_level_site.to_ascii_lowercase(),
            target_domain.to_ascii_lowercase(),
        );
        self.partitions
            .get(&key)
            .map(|list| {
                list.iter()
                    .filter(|c| !c.secure || is_https)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn clear_site(&mut self, top_level_site: &str) {
        let target = top_level_site.to_ascii_lowercase();
        self.partitions.retain(|(top, _), _| top != &target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolates_cookies_by_top_level_site() {
        let mut jar = PartitionedCookieJar::new();
        jar.set_cookie(
            "site-a.com",
            Cookie {
                name: "sid".to_owned(),
                value: "123".to_owned(),
                domain: "tracker.net".to_owned(),
                path: "/".to_owned(),
                secure: true,
                http_only: true,
                same_site: SameSite::Lax,
            },
            true,
        );
        assert_eq!(jar.cookies_for("site-a.com", "tracker.net", true).len(), 1);
        assert_eq!(jar.cookies_for("site-b.com", "tracker.net", true).len(), 0);
    }
}
