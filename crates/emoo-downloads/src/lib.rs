use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    Queued,
    Downloading,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct DownloadItem {
    pub id: u64,
    pub url: String,
    pub filename: String,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub state: DownloadState,
}

/// إزالة مسارات التنقل الخبيثة (Path Traversal) والأحرف غير الآمنة من اسم الملف
pub fn sanitize_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("download.bin");
    let cleaned: String = base
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\0'))
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "download.bin".to_owned()
    } else {
        trimmed.chars().take(180).collect()
    }
}

pub struct DownloadManager {
    next_id: u64,
    items: HashMap<u64, DownloadItem>,
}

impl Default for DownloadManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DownloadManager {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            items: HashMap::new(),
        }
    }

    pub fn enqueue(&mut self, url: &str, raw_filename: &str, total_bytes: Option<u64>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.items.insert(
            id,
            DownloadItem {
                id,
                url: url.to_owned(),
                filename: sanitize_filename(raw_filename),
                received_bytes: 0,
                total_bytes,
                state: DownloadState::Downloading,
            },
        );
        id
    }

    pub fn advance(&mut self, id: u64, chunk_bytes: u64) {
        if let Some(item) = self.items.get_mut(&id) {
            if item.state == DownloadState::Downloading {
                item.received_bytes += chunk_bytes;
                if let Some(total) = item.total_bytes {
                    if item.received_bytes >= total {
                        item.received_bytes = total;
                        item.state = DownloadState::Completed;
                    }
                }
            }
        }
    }

    pub fn pause(&mut self, id: u64) {
        if let Some(item) = self.items.get_mut(&id) {
            if item.state == DownloadState::Downloading {
                item.state = DownloadState::Paused;
            }
        }
    }

    pub fn resume(&mut self, id: u64) {
        if let Some(item) = self.items.get_mut(&id) {
            if item.state == DownloadState::Paused {
                item.state = DownloadState::Downloading;
            }
        }
    }

    pub fn state_of(&self, id: u64) -> Option<DownloadState> {
        self.items.get(&id).map(|i| i.state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_paths_and_tracks_pause_resume_completion() {
        assert_eq!(sanitize_filename("../../evil/file?.exe"), "file.exe");
        let mut mgr = DownloadManager::new();
        let id = mgr.enqueue("https://example.com/a.zip", "a.zip", Some(100));
        mgr.advance(id, 40);
        mgr.pause(id);
        assert_eq!(mgr.state_of(id), Some(DownloadState::Paused));
        mgr.resume(id);
        mgr.advance(id, 60);
        assert_eq!(mgr.state_of(id), Some(DownloadState::Completed));
    }
}
