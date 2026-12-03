use crate::{docker, history::History, oom, policy::Config};
use serde::Serialize;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
    Skip,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub ok: usize,
    pub warn: usize,
    pub fail: usize,
    pub skip: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub version: String,
    pub checks: Vec<Check>,
    pub summary: Summary,
    pub exit_code: i32,
}

pub fn run(_cfg: &Config, json: bool) -> i32 {
    let report = build_report();
    if json {
        match serde_json::to_string_pretty(&report) {
            Ok(text) => println!("{}", text),
            Err(e) => {
                eprintln!("json error: {}", e);
                return 2;
            }
        }
    } else {
        print_text(&report);
    }
    report.exit_code
}

fn build_report() -> Report {
    let checks = vec![
        check_config(),
        check_data_dir(),
        check_proc(),
        check_docker(),
        check_journal(),
        check_notify(),
        check_systemd_run(),
    ];
    summarize(checks)
}

fn summarize(checks: Vec<Check>) -> Report {
    let mut summary = Summary {
        ok: 0,
        warn: 0,
        fail: 0,
        skip: 0,
    };
    for c in &checks {
        match c.status {
            CheckStatus::Ok => summary.ok += 1,
            CheckStatus::Warn => summary.warn += 1,
            CheckStatus::Fail => summary.fail += 1,
            CheckStatus::Skip => summary.skip += 1,
        }
    }
    let exit_code = if summary.fail > 0 {
        2
    } else if summary.warn > 0 {
        1
    } else {
        0
    };
    Report {
        version: env!("CARGO_PKG_VERSION").to_string(),
        checks,
        summary,
        exit_code,
    }
}

fn check(name: &str, status: CheckStatus, detail: impl Into<String>, hint: Option<&str>) -> Check {
    Check {
        name: name.to_string(),
        status,
        detail: detail.into(),
        hint: hint.map(|s| s.to_string()),
    }
}

fn check_config() -> Check {
    let path = Config::path();
    match fs::read_to_string(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => check(
            "config",
            CheckStatus::Warn,
            format!("{} missing; using defaults", path.display()),
            Some("create config from config.toml.example if you want custom settings"),
        ),
        Err(e) => check(
            "config",
            CheckStatus::Fail,
            format!("{} unreadable: {}", path.display(), e),
            Some("fix file permissions or remove the broken config file"),
        ),
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(cfg) => {
                if cfg.mode != "observe" && cfg.mode != "enforce" {
                    check(
                        "config",
                        CheckStatus::Warn,
                        format!(
                            "{} loaded but mode '{}' is unknown",
                            path.display(),
                            cfg.mode
                        ),
                        Some("use mode = \"observe\" or \"enforce\""),
                    )
                } else {
                    check(
                        "config",
                        CheckStatus::Ok,
                        format!("{} (mode={})", path.display(), cfg.mode),
                        None,
                    )
                }
            }
            Err(e) => check(
                "config",
                CheckStatus::Fail,
                format!("{} invalid TOML: {}", path.display(), e),
                Some("fix the TOML syntax or restore from config.toml.example"),
            ),
        },
    }
}

fn check_data_dir() -> Check {
    let dir = History::data_dir();
    match fs::metadata(&dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => check(
            "data_dir",
            CheckStatus::Warn,
            format!("{} missing", dir.display()),
            Some("it will be created when daemon/tui records history"),
        ),
        Err(e) => check(
            "data_dir",
            CheckStatus::Warn,
            format!("{} unreadable: {}", dir.display(), e),
            Some("check directory permissions"),
        ),
        Ok(meta) => {
            if !meta.is_dir() {
                return check(
                    "data_dir",
                    CheckStatus::Fail,
                    format!("{} is not a directory", dir.display()),
                    Some("remove or rename the path"),
                );
            }
            let writable = is_writable(&dir);
            let readable = fs::read_dir(&dir).is_ok();
            match (readable, writable) {
                (true, true) => check(
                    "data_dir",
                    CheckStatus::Ok,
                    format!("{} readable/writable", dir.display()),
                    None,
                ),
                (true, false) => check(
                    "data_dir",
                    CheckStatus::Warn,
                    format!("{} not writable", dir.display()),
                    Some("fix permissions; history/learned costs cannot be saved"),
                ),
                _ => check(
                    "data_dir",
                    CheckStatus::Warn,
                    format!("{} not readable", dir.display()),
                    Some("check directory permissions"),
                ),
            }
        }
    }
}

fn is_writable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let c = match std::ffi::CString::new(path.as_os_str().as_bytes()) {
        Ok(c) => c,
        Err(_) => return false,
    };
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

fn check_proc() -> Check {
    let required = ["/proc/meminfo", "/proc/loadavg"];
    for p in required {
        if let Err(e) = fs::read_to_string(p) {
            return check(
                "proc",
                CheckStatus::Fail,
                format!("{} unreadable: {}", p, e),
                Some("run on Linux with /proc mounted"),
            );
        }
    }
    let pressure = fs::read_to_string("/proc/pressure/memory");
    match pressure {
        Ok(_) => check(
            "proc",
            CheckStatus::Ok,
            "/proc meminfo/loadavg/pressure readable".to_string(),
            None,
        ),
        Err(e) => check(
            "proc",
            CheckStatus::Warn,
            format!("/proc/pressure/memory unreadable: {}", e),
            Some("PSI may be unavailable; kernel needs CONFIG_PSI"),
        ),
    }
}

fn check_docker() -> Check {
    let socket = "/var/run/docker.sock";
    match fs::symlink_metadata(socket) {
        Err(e) if e.kind() == ErrorKind::NotFound => check(
            "docker",
            CheckStatus::Warn,
            "Docker socket not found".to_string(),
            Some("Docker is optional; install/start Docker if you want container features"),
        ),
        Err(e) => check(
            "docker",
            CheckStatus::Warn,
            format!("Docker socket unreadable: {}", e),
            Some("check /var/run/docker.sock permissions"),
        ),
        Ok(meta) => {
            if !meta.file_type().is_socket() {
                return check(
                    "docker",
                    CheckStatus::Warn,
                    format!("{} exists but is not a socket", socket),
                    Some("check Docker installation"),
                );
            }
            let mode = meta.permissions().mode() & 0o777;
            let detail = format!(
                "socket mode {:o} uid {} gid {}",
                mode,
                meta.uid(),
                meta.gid()
            );
            match docker::list(false) {
                Ok(containers) => check(
                    "docker",
                    CheckStatus::Ok,
                    format!("{}; {} running container(s)", detail, containers.len()),
                    None,
                ),
                Err(e) => {
                    let hint = if e.to_lowercase().contains("permission denied") {
                        "add your user to the docker group (grants Docker host control) or run with appropriate access"
                    } else {
                        "Docker is optional; ensure the daemon is running and socket is accessible"
                    };
                    check(
                        "docker",
                        CheckStatus::Warn,
                        format!("{}; {}", detail, e),
                        Some(hint),
                    )
                }
            }
        }
    }
}

fn check_journal() -> Check {
    let probe = oom::probe(1);
    if probe.available {
        return check("journal", CheckStatus::Ok, probe.detail, None);
    }
    let lower = probe.detail.to_lowercase();
    let hint = if lower.contains("no such file") || lower.contains("not found") {
        "install systemd/journalctl if you want OOM evidence"
    } else if lower.contains("permission") || lower.contains("access") {
        "add user to systemd-journal/adm group or adjust journal permissions"
    } else {
        "journal evidence is optional; check journalctl access on this system"
    };
    check(
        "journal",
        CheckStatus::Warn,
        format!("journal unavailable: {}", probe.detail),
        Some(hint),
    )
}

fn check_notify() -> Check {
    let cfg_path = Config::path();
    let notifications_enabled = fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|t| toml::from_str::<Config>(&t).ok())
        .map(|c| c.notifications.enabled)
        .unwrap_or(true);
    if !notifications_enabled {
        return check(
            "notify",
            CheckStatus::Skip,
            "notifications disabled in config".to_string(),
            None,
        );
    }
    let has_session = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        || std::env::var_os("DISPLAY").is_some()
        || std::env::var_os("WAYLAND_DISPLAY").is_some();
    match Command::new("notify-send").arg("--version").output() {
        Ok(out) if out.status.success() => {
            let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if ver.is_empty() {
                "notify-send available".to_string()
            } else {
                ver
            };
            if has_session {
                check("notify", CheckStatus::Ok, detail, None)
            } else {
                check(
                    "notify",
                    CheckStatus::Warn,
                    format!("{}; no desktop session env detected", detail),
                    Some("run in a desktop session or disable notifications"),
                )
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            check(
                "notify",
                CheckStatus::Warn,
                format!(
                    "notify-send probe failed: {}",
                    if stderr.is_empty() {
                        out.status.to_string()
                    } else {
                        stderr
                    }
                ),
                Some("install libnotify-bin/notify-send for desktop notifications"),
            )
        }
        Err(e) if e.kind() == ErrorKind::NotFound => check(
            "notify",
            CheckStatus::Warn,
            "notify-send not found".to_string(),
            Some("install notify-send (libnotify) or disable notifications in config"),
        ),
        Err(e) => check(
            "notify",
            CheckStatus::Warn,
            format!("notify-send unavailable: {}", e),
            Some("check desktop notification setup"),
        ),
    }
}

fn check_systemd_run() -> Check {
    match Command::new("systemd-run").arg("--version").output() {
        Ok(out) if out.status.success() => {
            let has_user_session = std::env::var_os("XDG_RUNTIME_DIR").is_some()
                || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some();
            if has_user_session {
                check(
                    "systemd-run",
                    CheckStatus::Ok,
                    "systemd-run available".to_string(),
                    None,
                )
            } else {
                check(
                    "systemd-run",
                    CheckStatus::Warn,
                    "systemd-run found but user session env missing".to_string(),
                    Some("run as a logged-in user with systemd --user for guarded launches"),
                )
            }
        }
        Ok(out) => check(
            "systemd-run",
            CheckStatus::Warn,
            format!("systemd-run probe failed: {}", out.status),
            Some("install systemd user tools for guarded launches"),
        ),
        Err(e) if e.kind() == ErrorKind::NotFound => check(
            "systemd-run",
            CheckStatus::Warn,
            "systemd-run not found".to_string(),
            Some("guarded launches need systemd-run --user"),
        ),
        Err(e) => check(
            "systemd-run",
            CheckStatus::Warn,
            format!("systemd-run unavailable: {}", e),
            None,
        ),
    }
}

fn print_text(report: &Report) {
    println!("lightguard doctor {}", report.version);
    for c in &report.checks {
        let status = match c.status {
            CheckStatus::Ok => "OK",
            CheckStatus::Warn => "WARN",
            CheckStatus::Fail => "FAIL",
            CheckStatus::Skip => "SKIP",
        };
        println!("{:<12} {:<5} {}", c.name, status, c.detail);
        if let Some(hint) = &c.hint {
            println!("{:<12}       hint: {}", "", hint);
        }
    }
    println!(
        "{} ok, {} warnings, {} failed, {} skipped",
        report.summary.ok, report.summary.warn, report.summary.fail, report.summary.skip
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarize_exit_codes() {
        let r = summarize(vec![check("a", CheckStatus::Ok, "x", None)]);
        assert_eq!(r.exit_code, 0);
        let r = summarize(vec![check("a", CheckStatus::Warn, "x", None)]);
        assert_eq!(r.exit_code, 1);
        let r = summarize(vec![
            check("a", CheckStatus::Warn, "x", None),
            check("b", CheckStatus::Fail, "x", None),
        ]);
        assert_eq!(r.exit_code, 2);
    }

    #[test]
    fn json_has_summary() {
        let r = summarize(vec![check("a", CheckStatus::Skip, "x", None)]);
        let v = serde_json::to_value(&r).expect("json");
        assert_eq!(v["summary"]["skip"], 1);
        assert_eq!(v["exit_code"], 0);
    }
}
