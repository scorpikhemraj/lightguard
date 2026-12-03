use crate::{
    docker, free_memory, guarded_command, history::History, mem, oom, policy::Config, predict,
    procs, record_stopped,
};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn tool_definitions() -> Value {
    json!([
        {
            "name": "status",
            "description": "Current RAM, swap, pressure, temperature, load and forecast",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "top",
            "description": "Heaviest processes by resident memory",
            "inputSchema": {
                "type": "object",
                "properties": { "limit": { "type": "integer", "description": "number of processes", "default": 15 } }
            }
        },
        {
            "name": "containers",
            "description": "Docker containers with memory and CPU usage",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "oom_log",
            "description": "Recent OOM kills and GNOME session restarts",
            "inputSchema": {
                "type": "object",
                "properties": { "hours": { "type": "integer", "description": "look-back window", "default": 24 } }
            }
        },
        {
            "name": "explain_oom",
            "description": "Explain why a restart or OOM kill happened using real journal evidence",
            "inputSchema": {
                "type": "object",
                "properties": { "hours": { "type": "integer", "description": "look-back window", "default": 24 } }
            }
        },
        {
            "name": "forecast",
            "description": "Pressure forecast and time to critical memory",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "whatif",
            "description": "Check whether an app can be launched safely with current headroom",
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string", "description": "application name or command" } },
                "required": ["name"]
            }
        },
        {
            "name": "incident_report",
            "description": "Incident summary with events, forecast, duplicates and top memory user; supports markdown format",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "hours": { "type": "integer", "description": "look-back window", "default": 24 },
                    "format": { "type": "string", "description": "text or markdown", "default": "text" }
                }
            }
        },
        {
            "name": "free",
            "description": "Stop optional containers and terminate one heavy non-protected process to free memory",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "pause_stack",
            "description": "Stop one named Docker container",
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string", "description": "container name" } },
                "required": ["name"]
            }
        },
        {
            "name": "guard_run",
            "description": "Free memory if needed, then launch a command with a MemoryMax cap",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "command": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "executable followed by arguments"
                    }
                },
                "required": ["command"]
            }
        }
    ])
}

fn hours_arg(args: &Value) -> u32 {
    args.get("hours").and_then(Value::as_u64).unwrap_or(24) as u32
}

fn status_text(cfg: &Config) -> String {
    let snap = mem::snapshot();
    let forecast = predict::forecast(
        &History::new().recent(40),
        cfg.critical_available_mb,
        cfg.critical_swap_pct,
    );
    format!(
        "RAM: {} / {} MB available\nSwap: {:.1}% used\nPressure: memory full {:.2}, some {:.2}, CPU {:.2}\nTemperature: {:.0} C\nDisk: {:.0}% used\nLoad: {:.2}\nCommitted: {} MB\nForecast: {} (slope {:.1} MB/s, ETA {:?})\nMode: {}",
        snap.mem.available_mb,
        snap.mem.total_mb,
        snap.mem.swap_pct,
        snap.psi_mem_full,
        snap.psi_mem_some,
        snap.psi_cpu_some,
        snap.temp_c,
        snap.disk_used_pct,
        snap.load1,
        snap.mem.committed_mb,
        forecast.message,
        forecast.slope_mb_s,
        forecast.eta_secs,
        cfg.mode
    )
}

fn top_text(limit: usize) -> String {
    let mut lines = vec![format!(
        "{:<8} {:<6} {:>9} {}",
        "PID", "USER", "RSS(MB)", "COMMAND"
    )];
    for proc in procs::list().iter().take(limit) {
        lines.push(format!(
            "{:<8} {:<6} {:>9} {}",
            proc.pid,
            if proc.is_root { "root" } else { "user" },
            proc.rss_mb,
            proc.name
        ));
    }
    lines.join("\n")
}

fn containers_text() -> String {
    match docker::views() {
        Ok(views) => {
            let mut lines = vec![format!(
                "{:<12} {:<30} {:<24} {:>9} {:>9} {:>7} STATUS",
                "ID", "NAME", "IMAGE", "MEM(MB)", "LIMIT", "CPU%"
            )];
            for view in views {
                let id: String = view.id.chars().take(12).collect();
                let image: String = view.image.chars().take(24).collect();
                lines.push(format!(
                    "{:<12} {:<30} {:<24} {:>9} {:>9} {:>7.1} {}",
                    id, view.name, image, view.mem_mb, view.limit_mb, view.cpu_pct, view.status
                ));
            }
            lines.join("\n")
        }
        Err(error) => format!("docker unavailable: {}", error),
    }
}

fn command_from_args(args: &Value) -> Vec<String> {
    match args.get("command") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect(),
        Some(Value::String(text)) => text.split_whitespace().map(String::from).collect(),
        _ => Vec::new(),
    }
}

fn dispatch(cfg: &Config, name: &str, args: &Value) -> String {
    match name {
        "status" => status_text(cfg),
        "top" => top_text(args.get("limit").and_then(Value::as_u64).unwrap_or(15) as usize),
        "containers" => containers_text(),
        "oom_log" => {
            let events = oom::recent(hours_arg(args));
            if events.is_empty() {
                "No OOM kills or session restarts found.".to_string()
            } else {
                events
                    .iter()
                    .map(|e| format!("{} [{}] {}", e.timestamp, e.kind, e.detail))
                    .collect::<Vec<String>>()
                    .join("\n")
            }
        }
        "explain_oom" => {
            let events = oom::recent(hours_arg(args));
            let mut text = oom::explain(&events);
            let snap = mem::snapshot();
            text.push_str(&format!(
                "\nCurrent state: {} MB available, {:.0}% swap used.\nLikely cause: memory exhaustion from resident processes and containers, not overheating (temperature {:.0} C).",
                snap.mem.available_mb, snap.mem.swap_pct, snap.temp_c
            ));
            text
        }
        "forecast" => {
            let forecast = predict::forecast(
                &History::new().recent(40),
                cfg.critical_available_mb,
                cfg.critical_swap_pct,
            );
            format!(
                "{}\nslope {:.1} MB/s, swap slope {:.2} %/s, ETA {:?}, samples {}",
                forecast.message,
                forecast.slope_mb_s,
                forecast.swap_slope_pct_s,
                forecast.eta_secs,
                forecast.samples
            )
        }
        "whatif" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut costs = cfg.launch_cost_mb.clone();
            if let Some(learned) = History::new().cost(&name) {
                costs.insert(name.clone(), learned);
            }
            let (safe, message) =
                predict::can_launch(mem::snapshot().mem.available_mb, &costs, &name);
            format!(
                "{}: {} ({})",
                name,
                if safe { "SAFE" } else { "NEEDS CLEANUP" },
                message
            )
        }
        "incident_report" => {
            let format = match args.get("format").and_then(Value::as_str) {
                Some("markdown") => crate::report::ReportFormat::Markdown,
                _ => crate::report::ReportFormat::Text,
            };
            crate::report::render_incident_report(hours_arg(args), cfg, format)
        }
        "free" => free_memory(cfg, true).join("\n"),
        "pause_stack" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            match docker::stop(&name) {
                Ok(()) => {
                    record_stopped(&name);
                    format!("stopped {}", name)
                }
                Err(error) => format!("failed to stop {}: {}", name, error),
            }
        }
        "guard_run" => {
            let command = command_from_args(args);
            guarded_command(cfg, &command, true)
        }
        other => format!("unknown tool: {}", other),
    }
}

pub fn run(cfg: Config) -> Result<(), Box<dyn std::error::Error>> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut output = stdout.lock();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(value) => value,
            Err(error) => {
                eprintln!("stdin error: {}", error);
                break;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("invalid json: {}", error);
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let response = match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "lightguard", "version": env!("CARGO_PKG_VERSION") }
                }
            })),
            "notifications/initialized" => None,
            "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_definitions() }
            })),
            "tools/call" => {
                let params = request.get("params").cloned().unwrap_or(json!({}));
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                let text = dispatch(&cfg, &name, &arguments);
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": text }],
                        "isError": false
                    }
                }))
            }
            _ => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": "method not found" }
            })),
        };
        if let Some(response) = response {
            writeln!(output, "{}", serde_json::to_string(&response)?)?;
            output.flush()?;
        }
    }
    Ok(())
}
