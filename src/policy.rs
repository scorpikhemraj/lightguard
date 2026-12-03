use crate::docker::ContainerView;
use crate::mem::Snapshot;
use crate::predict::Forecast;
use crate::procs::{is_protected, ProcInfo};
use serde::Deserialize;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct NotificationConfig {
    pub enabled: bool,
    pub app_name: String,
    pub icon: String,
    pub ok_expire_ms: u64,
    pub warn_expire_ms: u64,
    pub critical_expire_ms: u64,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        NotificationConfig {
            enabled: true,
            app_name: "lightguard".to_string(),
            icon: "dialog-warning".to_string(),
            ok_expire_ms: 5000,
            warn_expire_ms: 12000,
            critical_expire_ms: 120000,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mode: String,
    pub interval_secs: u64,
    pub warn_available_mb: u64,
    pub critical_available_mb: u64,
    pub warn_swap_pct: f64,
    pub critical_swap_pct: f64,
    pub psi_critical_avg10: f64,
    pub cooldown_secs: u64,
    pub notifications: NotificationConfig,
    pub protected_processes: Vec<String>,
    pub protected_containers: Vec<String>,
    pub optional_containers: Vec<String>,
    pub kill_first_processes: Vec<String>,
    pub launch_cost_mb: std::collections::HashMap<String, f64>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: "observe".to_string(),
            interval_secs: 2,
            warn_available_mb: 1200,
            critical_available_mb: 700,
            warn_swap_pct: 70.0,
            critical_swap_pct: 90.0,
            psi_critical_avg10: 20.0,
            cooldown_secs: 90,
            notifications: NotificationConfig::default(),
            protected_processes: vec![
                "gnome-shell".into(),
                "opencode".into(),
                "lightguard".into(),
                "ptyxis".into(),
            ],
            protected_containers: vec!["ollama".into()],
            optional_containers: vec![
                "my-db".into(),
                "my-cache".into(),
                "my-web".into(),
                "my-proxy".into(),
                "redis".into(),
            ],
            kill_first_processes: vec!["brave".into(), "chrome".into(), "firefox".into()],
            launch_cost_mb: std::collections::HashMap::new(),
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        PathBuf::from(home).join(".config/lightguard/config.toml")
    }

    pub fn load() -> Self {
        Self::load_result().unwrap_or_default()
    }

    pub fn load_result() -> Result<Self, String> {
        let path = Self::path();
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        toml::from_str(&text).map_err(|e| e.to_string())
    }

    pub fn is_protected_container(&self, name: &str) -> bool {
        self.protected_containers
            .iter()
            .any(|p| p.eq_ignore_ascii_case(name))
    }

    pub fn set_mode(&self, mode: &str) -> Result<(), String> {
        let path = Self::path();
        let original = fs::read_to_string(&path).unwrap_or_default();
        let mut output = String::new();
        let mut replaced = false;
        for line in original.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("mode") && trimmed.contains('=') {
                output.push_str(&format!("mode = \"{}\"\n", mode));
                replaced = true;
            } else {
                output.push_str(line);
                output.push('\n');
            }
        }
        if !replaced {
            output.insert_str(0, &format!("mode = \"{}\"\n", mode));
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let backup = path.with_extension(format!("toml.bak.{}", stamp));
        let _ = fs::write(backup, &original);
        fs::write(&path, output).map_err(|error| error.to_string())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ActionKind {
    Notify,
    StopContainer,
    TerminateProcess,
}

#[derive(Clone, Debug)]
pub struct Action {
    pub kind: ActionKind,
    pub target: String,
    pub reason: String,
    pub severity: String,
}

fn preferred_kill<'a>(cfg: &Config, procs: &'a [ProcInfo]) -> Option<&'a ProcInfo> {
    let mut candidates: Vec<&ProcInfo> = procs
        .iter()
        .filter(|p| !p.is_root && p.rss_mb >= 200 && !is_protected(p, &cfg.protected_processes))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by(|a, b| {
        let a_preferred = cfg
            .kill_first_processes
            .iter()
            .any(|name| a.name.to_lowercase().contains(&name.to_lowercase()));
        let b_preferred = cfg
            .kill_first_processes
            .iter()
            .any(|name| b.name.to_lowercase().contains(&name.to_lowercase()));
        b_preferred
            .cmp(&a_preferred)
            .then_with(|| b.rss_mb.cmp(&a.rss_mb))
    });
    candidates.first().copied()
}

pub fn evaluate(
    cfg: &Config,
    snap: &Snapshot,
    forecast: &Forecast,
    procs: &[ProcInfo],
    containers: &[ContainerView],
    duplicates: &[String],
    runaways: &[String],
) -> Vec<Action> {
    let mut actions = Vec::new();
    let memory_critical = snap.mem.available_mb < cfg.critical_available_mb;
    let swap_critical = snap.mem.swap_pct > cfg.critical_swap_pct;
    let pressure_critical = snap.psi_mem_full > cfg.psi_critical_avg10;
    let forecast_critical = forecast.eta_secs.is_some_and(|secs| secs < 60);
    let critical = memory_critical || swap_critical || pressure_critical || forecast_critical;

    if critical {
        let reason = format!(
            "available {}MB, swap {:.0}%, PSI {:.1}, forecast {}",
            snap.mem.available_mb, snap.mem.swap_pct, snap.psi_mem_full, forecast.message
        );
        let container = cfg.optional_containers.iter().find_map(|preferred| {
            containers.iter().find(|c| {
                c.name == *preferred && c.state == "running" && !cfg.is_protected_container(&c.name)
            })
        });
        if let Some(container) = container {
            actions.push(Action {
                kind: ActionKind::StopContainer,
                target: container.name.clone(),
                reason: reason.clone(),
                severity: "critical".to_string(),
            });
        } else if let Some(proc) = preferred_kill(cfg, procs) {
            actions.push(Action {
                kind: ActionKind::TerminateProcess,
                target: format!("{} (pid {})", proc.name, proc.pid),
                reason: reason.clone(),
                severity: "critical".to_string(),
            });
        }
        actions.push(Action {
            kind: ActionKind::Notify,
            target: "memory critical".to_string(),
            reason,
            severity: "critical".to_string(),
        });
    } else if snap.mem.available_mb < cfg.warn_available_mb || snap.mem.swap_pct > cfg.warn_swap_pct
    {
        actions.push(Action {
            kind: ActionKind::Notify,
            target: "memory warning".to_string(),
            reason: format!(
                "available {}MB, swap {:.0}%, forecast {}",
                snap.mem.available_mb, snap.mem.swap_pct, forecast.message
            ),
            severity: "warn".to_string(),
        });
    }

    for name in duplicates {
        actions.push(Action {
            kind: ActionKind::Notify,
            target: format!("duplicate process group: {}", name),
            reason: "multiple instances detected; close one in the TUI".to_string(),
            severity: "info".to_string(),
        });
    }
    for name in runaways {
        actions.push(Action {
            kind: ActionKind::Notify,
            target: format!("runaway process: {}", name),
            reason: "memory growth rate above threshold".to_string(),
            severity: "warn".to_string(),
        });
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::MemInfo;

    #[test]
    fn critical_memory_triggers_action() {
        let cfg = Config::default();
        let snap = Snapshot {
            mem: MemInfo {
                available_mb: 200,
                swap_pct: 50.0,
                ..MemInfo::default()
            },
            ..Snapshot::default()
        };
        let actions = evaluate(&cfg, &snap, &Forecast::default(), &[], &[], &[], &[]);
        assert!(actions.iter().any(|a| a.kind == ActionKind::Notify));
        assert!(actions.iter().any(|a| a.severity == "critical"));
    }
}
