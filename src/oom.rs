use serde::Serialize;
use std::process::Command;

#[derive(Clone, Debug, Serialize)]
pub struct OomEvent {
    pub timestamp: String,
    pub kind: String,
    pub detail: String,
}

fn truncate(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

fn killed_process(line: &str) -> Option<String> {
    let marker = "Killed process ";
    let start = line.find(marker)? + marker.len();
    let rest = &line[start..];
    let mut parts = rest.split_whitespace();
    let pid = parts.next()?;
    let name = parts
        .next()
        .unwrap_or("?")
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
    Some(format!("pid {} ({})", pid, name))
}

#[derive(Clone, Debug)]
pub struct JournalProbe {
    pub available: bool,
    pub detail: String,
}

pub fn probe(hours: u32) -> JournalProbe {
    let output = Command::new("journalctl")
        .args([
            "--since",
            &format!("-{}hour", hours),
            "--no-pager",
            "-n",
            "0",
            "-o",
            "short-iso",
        ])
        .output();
    match output {
        Ok(result) if result.status.success() => JournalProbe {
            available: true,
            detail: "journalctl readable".to_string(),
        },
        Ok(result) => {
            let stderr = String::from_utf8_lossy(&result.stderr).trim().to_string();
            let detail = if stderr.is_empty() {
                format!("journalctl exited with {}", result.status)
            } else {
                stderr
            };
            JournalProbe {
                available: false,
                detail,
            }
        }
        Err(error) => JournalProbe {
            available: false,
            detail: error.to_string(),
        },
    }
}

pub fn recent(hours: u32) -> Vec<OomEvent> {
    let output = Command::new("journalctl")
        .args([
            "--since",
            &format!("-{}hour", hours),
            "--no-pager",
            "-o",
            "short-iso",
        ])
        .output();
    let text = match output {
        Ok(result) if result.status.success() => {
            String::from_utf8_lossy(&result.stdout).to_string()
        }
        _ => return Vec::new(),
    };
    let mut events = Vec::new();
    for line in text.lines() {
        let kind = if line.contains("Out of memory: Killed process") {
            "oom-kill"
        } else if line.contains("invoked oom-killer") {
            "oom-trigger"
        } else if line.contains("oom-kill:constraint") {
            "oom-summary"
        } else if line.contains("gnome-session-shutdown.target") {
            "session-restart"
        } else if line.contains("systemd-oomd") && line.contains("Killed") {
            "oomd-kill"
        } else {
            continue;
        };
        let timestamp = line.chars().take(25).collect::<String>();
        let detail = if kind == "oom-kill" {
            killed_process(line).unwrap_or_else(|| truncate(line, 220))
        } else {
            truncate(
                line.split_once(':')
                    .map(|parts| parts.1)
                    .unwrap_or(line)
                    .trim(),
                220,
            )
        };
        events.push(OomEvent {
            timestamp,
            kind: kind.to_string(),
            detail,
        });
    }
    events.reverse();
    events.truncate(200);
    events
}

pub fn explain(events: &[OomEvent]) -> String {
    if events.is_empty() {
        return "No OOM kills or session restarts found in the selected window.".to_string();
    }
    let kills: Vec<&OomEvent> = events.iter().filter(|e| e.kind == "oom-kill").collect();
    let restarts: Vec<&OomEvent> = events
        .iter()
        .filter(|e| e.kind == "session-restart")
        .collect();
    let mut lines = vec![format!(
        "Found {} OOM kill(s) and {} session restart(s).",
        kills.len(),
        restarts.len()
    )];
    for event in kills.iter().take(6) {
        lines.push(format!("{} killed {}", event.timestamp, event.detail));
    }
    for event in restarts.iter().take(4) {
        lines.push(format!("{} session restart signal", event.timestamp));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_killed_process() {
        let line = "kernel: Out of memory: Killed process 209975 (opencode) total-vm:1kB";
        assert_eq!(
            killed_process(line).as_deref(),
            Some("pid 209975 (opencode)")
        );
    }
}
