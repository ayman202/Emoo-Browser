use rustc_hash::FxHashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessHealth {
    Running,
    Suspended,
    Crashed,
}

#[derive(Debug, Clone)]
pub struct RendererProcess {
    pub pid: u32,
    pub origin: String,
    pub memory_limit_mb: u32,
    pub used_memory_mb: u32,
    pub health: ProcessHealth,
    pub restart_attempts: u8,
}

/// نموذج عزل المواقع (Site Isolation): عملية مستقلة لكل نطاق لمنع سرقة البيانات بين التبويبات
pub struct SiteIsolationManager {
    next_pid: u32,
    max_memory_per_origin_mb: u32,
    processes: FxHashMap<String, RendererProcess>,
}

impl SiteIsolationManager {
    pub fn new(max_memory_per_origin_mb: u32) -> Self {
        Self {
            next_pid: 1000,
            max_memory_per_origin_mb,
            processes: FxHashMap::default(),
        }
    }

    pub fn ensure_process(&mut self, origin: &str) -> &RendererProcess {
        let key = origin.to_ascii_lowercase();
        let next_pid = &mut self.next_pid;
        let limit = self.max_memory_per_origin_mb;
        self.processes.entry(key.clone()).or_insert_with(|| {
            let pid = *next_pid;
            *next_pid += 1;
            RendererProcess {
                pid,
                origin: key,
                memory_limit_mb: limit,
                used_memory_mb: 12,
                health: ProcessHealth::Running,
                restart_attempts: 0,
            }
        })
    }

    pub fn report_crash(&mut self, origin: &str) -> bool {
        let key = origin.to_ascii_lowercase();
        let Some(proc_info) = self.processes.get_mut(&key) else {
            return false;
        };
        proc_info.health = ProcessHealth::Crashed;
        if proc_info.restart_attempts < 3 {
            proc_info.restart_attempts += 1;
            proc_info.health = ProcessHealth::Running;
            proc_info.used_memory_mb = 12;
            return true;
        }
        false
    }

    pub fn process_for(&self, origin: &str) -> Option<&RendererProcess> {
        self.processes.get(&origin.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolates_origins_and_recovers_from_crashes() {
        let mut iso = SiteIsolationManager::new(256);
        let p1 = iso.ensure_process("https://bank.example").pid;
        let p2 = iso.ensure_process("https://ads.example").pid;
        assert_ne!(p1, p2);
        assert!(iso.report_crash("https://ads.example"));
        assert_eq!(iso.process_for("https://ads.example").unwrap().health, ProcessHealth::Running);
    }
}
