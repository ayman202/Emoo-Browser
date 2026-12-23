#[derive(Debug, Clone)]
pub struct HistoryRecord {
    pub url: String,
    pub title: String,
    pub visited_at_ms: u64,
    pub visit_count: u32,
}

#[derive(Debug, Clone)]
pub struct ClosedTabEntry {
    pub url: String,
    pub title: String,
}

/// مخزن سجل التصفح واقتراحات Omnibox مع دعم استعادة التبويبات المغلقة وحماية الوضع الخاص
#[derive(Default)]
pub struct SessionHistoryStore {
    entries: Vec<HistoryRecord>,
    closed_tabs: Vec<ClosedTabEntry>,
}

impl SessionHistoryStore {
    pub fn record_visit(&mut self, url: &str, title: &str, timestamp_ms: u64, is_private: bool) {
        if is_private {
            return; // لا يُحفظ أي نشاط من التبويبات الخاصة
        }
        if let Some(existing) = self.entries.iter_mut().find(|e| e.url == url) {
            existing.visit_count += 1;
            existing.visited_at_ms = timestamp_ms;
            existing.title = title.to_owned();
        } else {
            self.entries.push(HistoryRecord {
                url: url.to_owned(),
                title: title.to_owned(),
                visited_at_ms: timestamp_ms,
                visit_count: 1,
            });
        }
    }

    pub fn suggest(&self, query: &str, limit: usize) -> Vec<&HistoryRecord> {
        let q = query.trim().to_ascii_lowercase();
        let mut hits: Vec<&HistoryRecord> = self
            .entries
            .iter()
            .filter(|e| {
                q.is_empty()
                    || e.url.to_ascii_lowercase().contains(&q)
                    || e.title.to_ascii_lowercase().contains(&q)
            })
            .collect();
        hits.sort_by(|a, b| b.visit_count.cmp(&a.visit_count).then(b.visited_at_ms.cmp(&a.visited_at_ms)));
        hits.truncate(limit);
        hits
    }

    pub fn push_closed_tab(&mut self, url: String, title: String, is_private: bool) {
        if is_private {
            return;
        }
        self.closed_tabs.push(ClosedTabEntry { url, title });
        if self.closed_tabs.len() > 25 {
            self.closed_tabs.remove(0);
        }
    }

    pub fn reopen_last_closed(&mut self) -> Option<ClosedTabEntry> {
        self.closed_tabs.pop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_private_visits_and_reopens_closed_tabs() {
        let mut store = SessionHistoryStore::default();
        store.record_visit("https://secret.example", "Secret", 1, true);
        store.record_visit("https://docs.rs", "Docs.rs", 2, false);
        assert_eq!(store.suggest("", 10).len(), 1);
        store.push_closed_tab("https://rust-lang.org".to_owned(), "Rust".to_owned(), false);
        assert_eq!(store.reopen_last_closed().unwrap().url, "https://rust-lang.org");
    }
}
