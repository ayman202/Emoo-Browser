use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleLevel {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct ConsoleEntry {
    pub level: ConsoleLevel,
    pub message: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone)]
pub struct NetworkEntry {
    pub url: String,
    pub status: u16,
    pub duration_ms: u32,
    pub raw_bytes: usize,
    pub saved_bytes: usize,
    pub from_cache: bool,
    pub blocked_count: u32,
}

#[derive(Debug, Clone, Default)]
pub struct DomSnapshotSummary {
    pub headings: usize,
    pub paragraphs: usize,
    pub tables: usize,
    pub images: usize,
    pub links: usize,
}

/// جلسة أدوات المطور المعزولة لكل تبويب (محدودة الحجم لتجنّب تسرب الذاكرة)
pub struct DevToolsSession {
    max_entries: usize,
    pub console: VecDeque<ConsoleEntry>,
    pub network: VecDeque<NetworkEntry>,
    pub dom_summary: DomSnapshotSummary,
}

impl DevToolsSession {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(16),
            console: VecDeque::new(),
            network: VecDeque::new(),
            dom_summary: DomSnapshotSummary::default(),
        }
    }

    pub fn log(&mut self, level: ConsoleLevel, message: impl Into<String>, timestamp_ms: u64) {
        if self.console.len() >= self.max_entries {
            self.console.pop_front();
        }
        self.console.push_back(ConsoleEntry {
            level,
            message: message.into(),
            timestamp_ms,
        });
    }

    pub fn record_request(&mut self, entry: NetworkEntry) {
        if self.network.len() >= self.max_entries {
            self.network.pop_front();
        }
        self.network.push_back(entry);
    }

    pub fn total_saved_bytes(&self) -> usize {
        self.network.iter().map(|n| n.saved_bytes).sum()
    }

    pub fn clear(&mut self) {
        self.console.clear();
        self.network.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_bounded_network_and_console_events() {
        let mut dt = DevToolsSession::new(16);
        dt.log(ConsoleLevel::Info, "Page loaded", 100);
        dt.record_request(NetworkEntry {
            url: "https://example.com".to_owned(),
            status: 200,
            duration_ms: 42,
            raw_bytes: 12000,
            saved_bytes: 8500,
            from_cache: false,
            blocked_count: 2,
        });
        assert_eq!(dt.console.len(), 1);
        assert_eq!(dt.network.len(), 1);
        assert_eq!(dt.total_saved_bytes(), 8500);
    }
}
