mod docker;
mod doctor;
mod history;
mod mcp;
mod mem;
mod notify;
mod oom;
mod policy;
mod predict;
mod procs;
mod redact;
mod report;
mod tui;

use history::{now_secs, History, Sample};
use mem::Snapshot;
use policy::{ActionKind, Config};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

fn stopped_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home).join(".local/share/lightguard/stopped.txt")
}

pub fn record_stopped(name: &str) {
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(stopped_path())
    {
        let _ = writeln!(file, "{}", name);
    }
}

pub fn restore() -> Vec<String> {
    let mut log = Vec::new();
    let text = fs::read_to_string(stopped_path()).unwrap_or_default();
    for name in text.lines().filter(|line| !line.trim().is_empty()) {
        match docker::start(name) {
            Ok(()) => log.push(format!("started {}", name)),
            Err(error) => log.push(format!("start {} failed: {}", name, error)),
        }
    }
    let _ = fs::write(stopped_path(), "");
    log
}

pub fn free_memory(cfg: &Config, enforce: bool) -> Vec<String> {
    let mut log = Vec::new();
    let views = docker::views().unwrap_or_default();
    for preferred in &cfg.optional_containers {
        let available = mem::snapshot().mem.available_mb;
        if available >= 2500 {
            break;
        }
        let candidate = views.iter().find(|view| {
            view.name == *preferred
                && view.state == "running"
                && !cfg.is_protected_container(&view.name)
        });
        if let Some(view) = candidate {
            if enforce {
                match docker::stop(&view.name) {
                    Ok(()) => {
                        record_stopped(&view.name);
                        log.push(format!("stopped container {}", view.name));
                    }
                    Err(error) => log.push(format!("stop {} failed: {}", view.name, error)),
                }
            } else {
                log.push(format!("would stop container {}", view.name));
            }
        }
    }
    let available = mem::snapshot().mem.available_mb;
    if available < 1200 {
        let processes = procs::list();
        let candidate = processes.iter().find(|p| {
            !p.is_root && p.rss_mb >= 200 && !procs::is_protected(p, &cfg.protected_processes)
        });
        if let Some(proc) = candidate {
            if enforce {
                match procs::terminate(proc.pid) {
                    Ok(()) => log.push(format!("terminated {} (pid {})", proc.name, proc.pid)),
                    Err(error) => log.push(format!("terminate {} failed: {}", proc.name, error)),
                }
            } else {
                log.push(format!("would terminate {} (pid {})", proc.name, proc.pid));
            }
        }
    }
    if log.is_empty() {
        log.push("nothing to free".to_string());
    }
    log
}

pub fn guarded_command(cfg: &Config, command: &[String], detached: bool) -> String {
    if command.is_empty() {
        return "no command supplied".to_string();
    }
    let name = procs::basename(command[0].as_str());
    let available = mem::snapshot().mem.available_mb;
    let cost = predict::launch_cost(&cfg.launch_cost_mb, &name) as u64;
    let mut notes = Vec::new();
    if available < cost + 500 {
        notes.extend(free_memory(cfg, true));
    }
    let cap = (cost + 500).clamp(1200, 3500);
    let mut runner = std::process::Command::new("systemd-run");
    runner
        .arg("--user")
        .arg("--scope")
        .arg("-p")
        .arg(format!("MemoryMax={}M", cap))
        .arg("--");
    for part in command {
        runner.arg(part);
    }
    let result = if detached {
        runner.spawn().map(|_| ())
    } else {
        runner.status().map(|_| ())
    };
    match result {
        Ok(()) => {
            notes.push(format!("launched {} with MemoryMax={}M", name, cap));
            notes.join("\n")
        }
        Err(error) => {
            let mut fallback = std::process::Command::new(&command[0]);
            for part in command.iter().skip(1) {
                fallback.arg(part);
            }
            match fallback.status() {
                Ok(_) => {
                    notes.push(format!(
                        "launched {} without a memory cap (systemd-run failed: {})",
                        name, error
                    ));
                    notes.join("\n")
                }
                Err(second) => notes.join("\n") + &format!("\nlaunch failed: {}", second),
            }
        }
    }
}

fn sample_now(snap: &Snapshot, processes: &[procs::ProcInfo]) -> Sample {
    Sample {
        ts: now_secs(),
        available_mb: snap.mem.available_mb,
        swap_pct: snap.mem.swap_pct,
        psi_full: snap.psi_mem_full,
        top_name: processes
            .first()
            .map(|p| p.name.clone())
            .unwrap_or_default(),
        top_rss_mb: processes.first().map(|p| p.rss_mb).unwrap_or(0),
    }
}

pub fn forecast_from(history: &History, cfg: &Config) -> predict::Forecast {
    let samples = history.recent(40);
    if samples.is_empty() {
        let snap = mem::snapshot();
        let processes = procs::list();
        let mut temporary = History::new();
        for offset in 0..4 {
            let mut sample = sample_now(&snap, &processes);
            sample.ts -= (3 - offset) * cfg.interval_secs as i64;
            temporary.samples.push_back(sample);
        }
        predict::forecast(
            &temporary.recent(40),
            cfg.critical_available_mb,
            cfg.critical_swap_pct,
        )
    } else {
        predict::forecast(&samples, cfg.critical_available_mb, cfg.critical_swap_pct)
    }
}

fn print_status(cfg: &Config) {
    let snap = mem::snapshot();
    let forecast = forecast_from(&History::new(), cfg);
    println!(
        "RAM      {}/{} MB available, {:.0}% swap used",
        snap.mem.available_mb, snap.mem.total_mb, snap.mem.swap_pct
    );
    println!(
        "PRESSURE memory some {:.2} full {:.2} | CPU {:.2} | load {:.2}",
        snap.psi_mem_some, snap.psi_mem_full, snap.psi_cpu_some, snap.load1
    );
    println!(
        "SYSTEM   {:.0} C, disk {:.0}% used, committed {} MB",
        snap.temp_c, snap.disk_used_pct, snap.mem.committed_mb
    );
    println!(
        "FORECAST {} (slope {:.1} MB/s, {} samples)",
        forecast.message, forecast.slope_mb_s, forecast.samples
    );
    println!(
        "MODE     {} | interval {}s | cooldown {}s",
        cfg.mode, cfg.interval_secs, cfg.cooldown_secs
    );
}

fn print_top(limit: usize) {
    println!(
        "{:<8} {:<10} {:>9} {:<7} COMMAND",
        "PID", "USER", "RSS(MB)", "STATE"
    );
    for proc in procs::list().iter().take(limit) {
        println!(
            "{:<8} {:<10} {:>9} {:<7} {}",
            proc.pid,
            if proc.is_root { "root" } else { "user" },
            proc.rss_mb,
            proc.state,
            proc.name
        );
    }
}

fn print_containers() {
    match docker::views() {
        Ok(views) => {
            println!(
                "{:<12} {:<30} {:<24} {:>9} {:>9} {:>7} STATUS",
                "ID", "NAME", "IMAGE", "MEM(MB)", "LIMIT", "CPU%"
            );
            for view in views {
                let id: String = view.id.chars().take(12).collect();
                let image: String = view.image.chars().take(24).collect();
                println!(
                    "{:<12} {:<30} {:<24} {:>9} {:>9} {:>7.1} {}",
                    id, view.name, image, view.mem_mb, view.limit_mb, view.cpu_pct, view.status
                );
            }
        }
        Err(error) => println!("docker unavailable: {}", error),
    }
}

fn print_oom(hours: u32) {
    let events = oom::recent(hours);
    for event in &events {
        println!("{} [{}] {}", event.timestamp, event.kind, event.detail);
    }
    if events.is_empty() {
        println!("No OOM or session-restart events found.");
    }
}

fn daemon(cfg: Config) {
    let mut history = History::new();
    let mut previous = procs::list();
    let mut pending: std::collections::HashMap<String, (i64, u64)> =
        std::collections::HashMap::new();
    let mut containers = Vec::new();
    let mut last_docker = 0i64;
    let mut last_action = 0i64;
    let mut last_notification = 0i64;
    let mut had_alert = false;
    let mut notifier = notify::Notifier::new();
    eprintln!("lightguard daemon started in {} mode", cfg.mode);
    loop {
        let now = now_secs();
        let snap = mem::snapshot();
        let processes = procs::list();
        if now - last_docker >= 5 {
            containers = docker::views().unwrap_or_default();
            last_docker = now;
        }
        let names: std::collections::HashSet<String> =
            processes.iter().map(|p| p.name.clone()).collect();
        for name in &names {
            if !pending.contains_key(name) && !previous.iter().any(|p| &p.name == name) {
                pending.insert(name.clone(), (now, snap.mem.available_mb));
            }
        }
        let previous_for_detection = previous.clone();
        previous = processes.clone();
        let mut stale = Vec::new();
        for (name, (started, available)) in &pending {
            if now - started >= 20 {
                let drop_mb = available.saturating_sub(snap.mem.available_mb) as f64;
                if drop_mb > 50.0 {
                    history.set_cost(name.clone(), drop_mb);
                }
                stale.push(name.clone());
            }
        }
        for name in stale {
            pending.remove(&name);
        }
        history.push(sample_now(&snap, &processes));
        let forecast = forecast_from(&history, &cfg);
        let duplicates = procs::duplicates(&processes, 2);
        let runaways = predict::detect_runaway(
            &previous_for_detection,
            &processes,
            cfg.interval_secs as f64,
        );
        let actions = policy::evaluate(
            &cfg,
            &snap,
            &forecast,
            &processes,
            &containers,
            &duplicates,
            &runaways,
        );
        let notices: Vec<&policy::Action> = actions
            .iter()
            .filter(|action| action.kind == ActionKind::Notify)
            .collect();
        if !actions.is_empty() && now - last_action >= cfg.cooldown_secs as i64 {
            for action in &actions {
                eprintln!(
                    "[{}] {}: {} -> {}",
                    action.severity,
                    action.kind_descr(),
                    action.target,
                    action.reason
                );
                match action.kind {
                    ActionKind::Notify => {}
                    ActionKind::StopContainer if cfg.mode == "enforce" => {
                        if let Err(error) = docker::stop(&action.target) {
                            eprintln!("stop failed: {}", error);
                        } else {
                            record_stopped(&action.target);
                        }
                    }
                    ActionKind::TerminateProcess if cfg.mode == "enforce" => {
                        if let Some(pid) = action
                            .target
                            .rsplit(|c: char| !c.is_ascii_digit())
                            .find(|s| !s.is_empty())
                            .and_then(|s| s.parse::<i32>().ok())
                        {
                            if let Err(error) = procs::terminate(pid) {
                                eprintln!("terminate failed: {}", error);
                            }
                        }
                    }
                    _ => {}
                }
            }
            last_action = now;
        }
        if cfg.notifications.enabled {
            if !notices.is_empty() && now - last_notification >= cfg.cooldown_secs as i64 {
                if let Some(mut summary) = notify::build_summary(notices.iter().copied()) {
                    summary.expire_ms = notify::expire_ms(&summary.severity, &cfg.notifications);
                    notifier.update(
                        &summary,
                        &cfg.notifications.app_name,
                        &cfg.notifications.icon,
                    );
                    had_alert = true;
                    last_notification = now;
                }
            } else if notices.is_empty() && had_alert {
                let summary = notify::ok_notification(cfg.notifications.ok_expire_ms);
                notifier.update(
                    &summary,
                    &cfg.notifications.app_name,
                    &cfg.notifications.icon,
                );
                had_alert = false;
                last_notification = now;
            }
        }
        thread::sleep(Duration::from_secs(cfg.interval_secs));
    }
}

trait ActionDescription {
    fn kind_descr(&self) -> &'static str;
}

impl ActionDescription for policy::Action {
    fn kind_descr(&self) -> &'static str {
        match self.kind {
            ActionKind::Notify => "notify",
            ActionKind::StopContainer => "stop-container",
            ActionKind::TerminateProcess => "terminate-process",
        }
    }
}

fn print_help() {
    println!("lightguard {}", env!("CARGO_PKG_VERSION"));
    println!("usage: lightguard <command> [args]");
    println!("  --version                  print version and exit");
    println!("  status                     memory, pressure and forecast");
    println!("  top [n]                    heaviest processes (default 20)");
    println!("  containers                 docker containers with memory and CPU");
    println!("  oom-log [hours]            OOM kills and GNOME session restarts");
    println!("  forecast                   pressure forecast from history");
    println!("  whatif <name>              can this app be launched safely");
    println!("  incident-report [hours]    plain-text or markdown incident summary");
    println!("  doctor [--json]            check permissions, Docker, journal, notifications");
    println!("  free                       emergency cleanup (observe only: dry run)");
    println!("  enforce-free               emergency cleanup (executes actions)");
    println!("  restore                    restart containers stopped by lightguard");
    println!("  kill <pid>                 terminate one non-protected user process");
    println!("  guard run <cmd...>         launch a command with a memory cap");
    println!("  maintenance <cmd...>       free memory, then nice/ionice a command");
    println!("  daemon                     run the policy engine");
    println!("  tui                        full-screen dashboard");
    println!("  mcp                        Model Context Protocol stdio server");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        println!("lightguard {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let cfg = Config::load();
    match args.first().map(String::as_str) {
        Some("status") => print_status(&cfg),
        Some("top") => print_top(args.get(1).and_then(|v| v.parse().ok()).unwrap_or(20)),
        Some("containers") => print_containers(),
        Some("oom-log") => print_oom(args.get(1).and_then(|v| v.parse().ok()).unwrap_or(24)),
        Some("forecast") => {
            let forecast = forecast_from(&History::new(), &cfg);
            println!(
                "{} | slope {:.1} MB/s | swap slope {:.2} %/s | ETA {:?} | samples {}",
                forecast.message,
                forecast.slope_mb_s,
                forecast.swap_slope_pct_s,
                forecast.eta_secs,
                forecast.samples
            );
        }
        Some("whatif") => {
            let name = args.get(1).cloned().unwrap_or_default();
            let mut costs = cfg.launch_cost_mb.clone();
            if let Some(learned) = History::new().cost(&name) {
                costs.insert(name.clone(), learned);
            }
            let (safe, message) =
                predict::can_launch(mem::snapshot().mem.available_mb, &costs, &name);
            println!(
                "{}: {} ({})",
                name,
                if safe { "SAFE" } else { "NEEDS CLEANUP" },
                message
            );
        }
        Some("incident-report") => {
            let mut hours: u32 = 24;
            let mut format = report::ReportFormat::Text;
            let mut output: Option<String> = None;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--format" => {
                        i += 1;
                        if let Some(v) = args.get(i) {
                            format = if v == "markdown" {
                                report::ReportFormat::Markdown
                            } else {
                                report::ReportFormat::Text
                            };
                        }
                    }
                    "--output" => {
                        i += 1;
                        output = args.get(i).cloned();
                    }
                    v if !v.starts_with('-') => {
                        if let Ok(h) = v.parse::<u32>() {
                            hours = h;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            let text = report::render_incident_report(hours, &cfg, format);
            match output.as_deref() {
                Some("-") | None => println!("{}", text),
                Some(path) => {
                    if let Err(e) = std::fs::write(path, text) {
                        eprintln!("write failed: {}", e);
                        std::process::exit(1);
                    }
                }
            }
        }
        Some("doctor") => {
            let json = args.iter().skip(1).any(|a| a == "--json");
            std::process::exit(doctor::run(&cfg, json));
        }
        Some("free") => {
            for line in free_memory(&cfg, false) {
                println!("{}", line);
            }
        }
        Some("enforce-free") => {
            for line in free_memory(&cfg, true) {
                println!("{}", line);
            }
        }
        Some("restore") => {
            for line in restore() {
                println!("{}", line);
            }
        }
        Some("kill") => {
            let pid = args.get(1).and_then(|v| v.parse::<i32>().ok());
            match pid {
                Some(pid) => {
                    let processes = procs::list();
                    match processes.iter().find(|p| p.pid == pid) {
                        Some(proc)
                            if proc.is_root
                                || procs::is_protected(proc, &cfg.protected_processes) =>
                        {
                            println!("refusing to terminate protected/root process {}", proc.name);
                        }
                        Some(proc) => match procs::terminate(pid) {
                            Ok(()) => println!("terminated {} (pid {})", proc.name, pid),
                            Err(error) => println!("terminate failed: {}", error),
                        },
                        None => println!("pid {} not found", pid),
                    }
                }
                None => println!("usage: lightguard kill <pid>"),
            }
        }
        Some("guard") if args.get(1).map(String::as_str) == Some("run") => {
            println!("{}", guarded_command(&cfg, &args[2..], false));
        }
        Some("maintenance") => {
            let command = &args[1..];
            if command.is_empty() {
                println!("usage: lightguard maintenance <cmd...>");
            } else {
                for line in free_memory(&cfg, true) {
                    println!("{}", line);
                }
                let mut nice = std::process::Command::new("nice");
                nice.args(["-n", "19"]).arg("ionice").args(["-c", "3"]);
                for part in command {
                    nice.arg(part);
                }
                match nice.status() {
                    Ok(status) => println!("maintenance command exited with {}", status),
                    Err(error) => println!("maintenance command failed: {}", error),
                }
            }
        }
        Some("daemon") => daemon(cfg),
        Some("tui") => {
            if let Err(error) = tui::run(cfg) {
                eprintln!("tui failed: {}", error);
            }
        }
        Some("mcp") => {
            if let Err(error) = mcp::run(cfg) {
                eprintln!("mcp failed: {}", error);
                std::process::exit(1);
            }
        }
        _ => print_help(),
    }
}
