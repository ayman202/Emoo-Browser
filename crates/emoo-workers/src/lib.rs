use rustc_hash::FxHashMap;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerState {
    Active,
    SuspendedForBattery,
    Terminated,
}

#[derive(Debug, Clone)]
pub struct WorkerMessage {
    pub from_origin: String,
    pub payload: String,
}

/// مسجّل Web Workers وService Workers مع تجميد تلقائي لتوفير المعالج والبطارية
pub struct WorkerRegistry {
    next_id: u64,
    workers: FxHashMap<u64, (String, WorkerState)>,
    mailboxes: FxHashMap<u64, VecDeque<WorkerMessage>>,
    sw_cache: FxHashMap<String, FxHashMap<String, String>>,
}

impl Default for WorkerRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkerRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            workers: FxHashMap::default(),
            mailboxes: FxHashMap::default(),
            sw_cache: FxHashMap::default(),
        }
    }

    pub fn spawn(&mut self, origin: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.workers.insert(id, (origin.to_owned(), WorkerState::Active));
        self.mailboxes.insert(id, VecDeque::new());
        id
    }

    pub fn post_message(&mut self, worker_id: u64, from_origin: &str, payload: String) -> bool {
        let Some((owner, state)) = self.workers.get(&worker_id) else {
            return false;
        };
        if *state == WorkerState::Terminated || owner != from_origin {
            return false;
        }
        if let Some(q) = self.mailboxes.get_mut(&worker_id) {
            if q.len() < 128 {
                q.push_back(WorkerMessage {
                    from_origin: from_origin.to_owned(),
                    payload,
                });
                return true;
            }
        }
        false
    }

    pub fn suspend_origin(&mut self, origin: &str) -> usize {
        let mut count = 0;
        for (owner, state) in self.workers.values_mut() {
            if owner == origin && *state == WorkerState::Active {
                *state = WorkerState::SuspendedForBattery;
                count += 1;
            }
        }
        count
    }

    pub fn resume_origin(&mut self, origin: &str) {
        for (owner, state) in self.workers.values_mut() {
            if owner == origin && *state == WorkerState::SuspendedForBattery {
                *state = WorkerState::Active;
            }
        }
    }

    pub fn cache_put(&mut self, origin: &str, path: &str, body: String) {
        self.sw_cache
            .entry(origin.to_owned())
            .or_default()
            .insert(path.to_owned(), body);
    }

    pub fn cache_match(&self, origin: &str, path: &str) -> Option<&str> {
        self.sw_cache.get(origin)?.get(path).map(String::as_str)
    }

    pub fn state_of(&self, worker_id: u64) -> Option<WorkerState> {
        self.workers.get(&worker_id).map(|(_, s)| *s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolates_messages_and_suspends_background_workers() {
        let mut reg = WorkerRegistry::new();
        let w = reg.spawn("https://app.example");
        assert!(reg.post_message(w, "https://app.example", "sync".to_owned()));
        assert!(!reg.post_message(w, "https://other.example", "leak".to_owned()));
        assert_eq!(reg.suspend_origin("https://app.example"), 1);
        assert_eq!(reg.state_of(w), Some(WorkerState::SuspendedForBattery));
        reg.cache_put("https://app.example", "/index.html", "<html>ok</html>".to_owned());
        assert_eq!(reg.cache_match("https://app.example", "/index.html"), Some("<html>ok</html>"));
    }
}
