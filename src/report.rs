use crate::policy::Config;
use crate::{history::History, mem, oom, procs, redact::redact_text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportFormat {
    Text,
    Markdown,
}

fn esc_md(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

pub fn render_incident_report(hours: u32, cfg: &Config, format: ReportFormat) -> String {
    let events = oom::recent(hours);
    let history = History::load_readonly();
    let forecast = crate::forecast_from(&history, cfg);
    let processes = procs::list();
    let duplicates = procs::duplicates(&processes, 2);
    let top = history
        .recent(1)
        .first()
        .map(|s| format!("{} {}MB", s.top_name, s.top_rss_mb))
        .unwrap_or_else(|| "unknown".into());
    let snap = mem::snapshot();
    let journal = oom::probe(hours);

    match format {
        ReportFormat::Text => {
            let mut out = String::new();
            out.push_str(&oom::explain(&events));
            out.push('\n');
            out.push_str(&format!("Forecast: {}\n", forecast.message));
            if !duplicates.is_empty() {
                out.push_str(&format!(
                    "Duplicate process groups: {}\n",
                    duplicates.join(", ")
                ));
            }
            out.push_str(&format!("Top memory: {}\n", top));
            out
        }
        ReportFormat::Markdown => {
            let mut out = String::new();
            out.push_str("<!-- lightguard-incident-report:v1 -->\n\n");
            out.push_str("# Lightguard Incident Report\n\n");
            out.push_str(&format!("- Window: last {} hours\n", hours));
            out.push_str(&format!(
                "- Journal: {}\n",
                if journal.available {
                    "available"
                } else {
                    "unavailable"
                }
            ));
            out.push_str(&format!(
                "- History samples: {}\n\n",
                history.recent(2000).len()
            ));

            out.push_str("## Summary\n\n");
            out.push_str("| Metric | Value |\n| --- | --- |\n");
            out.push_str(&format!(
                "| RAM available | {} MB |\n",
                snap.mem.available_mb
            ));
            out.push_str(&format!("| Swap used | {:.1}% |\n", snap.mem.swap_pct));
            out.push_str(&format!(
                "| Memory pressure full | {:.2} |\n",
                snap.psi_mem_full
            ));
            out.push_str(&format!("| Forecast | {} |\n", esc_md(&forecast.message)));
            let kills = events.iter().filter(|e| e.kind == "oom-kill").count();
            let restarts = events
                .iter()
                .filter(|e| e.kind == "session-restart")
                .count();
            out.push_str(&format!("| OOM kills | {} |\n", kills));
            out.push_str(&format!("| Session restarts | {} |\n", restarts));
            out.push_str(&format!(
                "| Top memory | {} |\n\n",
                esc_md(&redact_text(&top))
            ));

            out.push_str("## Pressure Timeline\n\n");
            let mut samples = history.series(60);
            samples.sort_by_key(|s| s.ts);
            samples.dedup_by_key(|s| s.ts);
            if samples.is_empty() {
                out.push_str("_No persisted history samples for this window._\n\n");
            } else {
                out.push_str("| Time (epoch s) | Available MB | Swap % | PSI full | Top process | Top RSS MB |\n");
                out.push_str("| ---: | ---: | ---: | ---: | --- | ---: |\n");
                for s in samples {
                    out.push_str(&format!(
                        "| {} | {} | {:.1} | {:.2} | {} | {} |\n",
                        s.ts,
                        s.available_mb,
                        s.swap_pct,
                        s.psi_full,
                        esc_md(&redact_text(&s.top_name)),
                        s.top_rss_mb
                    ));
                }
                out.push('\n');
            }

            out.push_str("## Top Memory Users\n\n");
            if processes.is_empty() {
                out.push_str("_No process data available._\n\n");
            } else {
                out.push_str(
                    "| Rank | Process | RSS MB | Swap MB |\n| ---: | --- | ---: | ---: |\n",
                );
                for (i, p) in processes.iter().take(10).enumerate() {
                    out.push_str(&format!(
                        "| {} | {} | {} | {} |\n",
                        i + 1,
                        esc_md(&redact_text(&p.name)),
                        p.rss_mb,
                        p.swap_mb
                    ));
                }
                out.push('\n');
            }

            out.push_str("## OOM Events\n\n");
            if !journal.available {
                out.push_str(&format!(
                    "_Journal unavailable: {}_\n\n",
                    esc_md(&redact_text(&journal.detail))
                ));
            } else if events.is_empty() {
                out.push_str("_No OOM or session-restart events found._\n\n");
            } else {
                out.push_str("| Time | Kind | Detail |\n| --- | --- | --- |\n");
                for e in events.iter().take(50) {
                    out.push_str(&format!(
                        "| {} | {} | {} |\n",
                        esc_md(&e.timestamp),
                        esc_md(&e.kind),
                        esc_md(&redact_text(&e.detail))
                    ));
                }
                out.push('\n');
            }

            out.push_str("## Duplicate Process Groups\n\n");
            if duplicates.is_empty() {
                out.push_str("_None detected._\n\n");
            } else {
                for d in duplicates {
                    out.push_str(&format!("- {}\n", esc_md(&redact_text(&d))));
                }
                out.push('\n');
            }

            out.push_str("## Forecast\n\n");
            out.push_str("| Field | Value |\n| --- | --- |\n");
            out.push_str(&format!("| Message | {} |\n", esc_md(&forecast.message)));
            out.push_str(&format!(
                "| Memory slope | {:.1} MB/s |\n",
                forecast.slope_mb_s
            ));
            out.push_str(&format!(
                "| Swap slope | {:.2} %/s |\n",
                forecast.swap_slope_pct_s
            ));
            out.push_str(&format!(
                "| ETA | {} |\n",
                forecast
                    .eta_secs
                    .map(|s| format!("{}s", s))
                    .unwrap_or_else(|| "none".into())
            ));
            out.push_str(&format!("| Samples | {} |\n", forecast.samples));
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_escapes_pipes() {
        assert_eq!(esc_md("a|b"), "a\\|b");
    }
}
