//! Real host CPU, memory, disk, and managed-agent process telemetry via `sysinfo`.

use std::collections::HashSet;
use sysinfo::{Disks, ProcessesToUpdate, System};

#[derive(Debug, Clone, Default)]
pub struct SystemMetricsSnapshot {
    pub available: bool,
    pub host_os: String,
    pub cpu_percent: f32,
    pub memory_percent: f32,
    pub memory_used_mb: f64,
    pub memory_total_mb: f64,
    pub disk_percent: f32,
    pub disk_used_gb: f64,
    pub disk_total_gb: f64,
    pub agents_rss_mb: f64,
    pub active_agent_pids: usize,
}

pub struct SystemMetricsCollector {
    sys: Option<System>,
    disks: Option<Disks>,
    host_os: String,
}

impl Default for SystemMetricsCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemMetricsCollector {
    pub fn new() -> Self {
        let mut sys = System::new_all().ok();
        if let Some(ref mut s) = sys {
            s.refresh_cpu_usage();
            s.refresh_memory();
        }
        let disks = Disks::new_with_refreshed_list().ok();
        let distro = System::name()
            .unwrap_or_else(|_| crate::platform::host_os_family().into());
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let host_os = if desktop.is_empty() {
            distro
        } else {
            format!("{distro} • {desktop}")
        };
        Self {
            sys,
            disks,
            host_os,
        }
    }

    pub fn sample(&mut self, agent_pids: &[u32], project_path: &str) -> SystemMetricsSnapshot {
        let Some(ref mut sys) = self.sys else {
            return SystemMetricsSnapshot {
                available: false,
                host_os: self.host_os.clone(),
                ..Default::default()
            };
        };

        sys.refresh_cpu_usage();
        sys.refresh_memory();
        if let Some(ref mut disks) = self.disks {
            disks.refresh(false);
        }

        let cpu_percent = sys.global_cpu_usage();
        let total_mem = sys.total_memory() as f64;
        let used_mem = sys.used_memory() as f64;
        let memory_percent = if total_mem > 0.0 {
            ((used_mem / total_mem) * 100.0) as f32
        } else {
            0.0
        };

        let fallback_dir = std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir());
        let raw_target = if project_path.is_empty() {
            fallback_dir
        } else {
            std::path::PathBuf::from(project_path)
        };
        let canon_target = raw_target.canonicalize().unwrap_or(raw_target);
        let target_str = canon_target.to_string_lossy();
        let target_clean = target_str.strip_prefix(r"\\?\").unwrap_or(&target_str);
        let mut best_mount_len = 0usize;
        let mut disk_total = 0u64;
        let mut disk_avail = 0u64;
        if let Some(ref disks) = self.disks {
            for d in disks {
                let m = d.mount_point().to_string_lossy();
                let matches_mount = if cfg!(windows) {
                    target_clean
                        .to_ascii_lowercase()
                        .starts_with(&m.to_ascii_lowercase())
                } else {
                    target_clean.starts_with(m.as_ref())
                };
                if matches_mount && m.len() >= best_mount_len {
                    best_mount_len = m.len();
                    disk_total = d.total_space();
                    disk_avail = d.available_space();
                }
            }
            if disk_total == 0
                && let Some(first) = disks.into_iter().next()
            {
                disk_total = first.total_space();
                disk_avail = first.available_space();
            }
        }
        let disk_used = disk_total.saturating_sub(disk_avail);
        let disk_percent = if disk_total > 0 {
            ((disk_used as f64 / disk_total as f64) * 100.0) as f32
        } else {
            0.0
        };

        let mut rss_bytes: u64 = 0;
        let mut active_pids = 0usize;
        if !agent_pids.is_empty() {
            let pids: Vec<sysinfo::Pid> = agent_pids
                .iter()
                .filter(|&&p| p > 0)
                .map(|&p| sysinfo::Pid::from_u32(p))
                .collect();
            let _ = sys.refresh_processes(ProcessesToUpdate::Some(&pids), true);
            let wanted: HashSet<sysinfo::Pid> = pids.into_iter().collect();
            for (pid, proc_info) in sys.processes() {
                if wanted.contains(pid) {
                    active_pids += 1;
                    rss_bytes += proc_info.memory();
                }
            }
        }

        SystemMetricsSnapshot {
            available: true,
            host_os: self.host_os.clone(),
            cpu_percent,
            memory_percent,
            memory_used_mb: used_mem / (1024.0 * 1024.0),
            memory_total_mb: total_mem / (1024.0 * 1024.0),
            disk_percent,
            disk_used_gb: disk_used as f64 / (1024.0 * 1024.0 * 1024.0),
            disk_total_gb: disk_total as f64 / (1024.0 * 1024.0 * 1024.0),
            agents_rss_mb: rss_bytes as f64 / (1024.0 * 1024.0),
            active_agent_pids: active_pids,
        }
    }
}
