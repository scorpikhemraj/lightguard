use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sample {
    pub ts: i64,
    pub available_mb: u64,
    pub swap_pct: f64,
    pub psi_full: f64,
    pub top_name: String,
    pub top_rss_mb: u64,
}

pub struct History {
    pub samples: VecDeque<Sample>,
    pub costs: HashMap<String, f64>,
    path: PathBuf,
    costs_path: PathBuf,
    since_compact: usize,
}

impl History {
    pub fn data_dir() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        PathBuf::from(home).join(".local/share/lightguard")
    }

    pub fn history_path() -> PathBuf {
        Self::data_dir().join("history.jsonl")
    }

    pub fn costs_path() -> PathBuf {
        Self::data_dir().join("launch_costs.json")
    }

    pub fn new() -> Self {
        let dir = Self::data_dir();
        let _ = fs::create_dir_all(&dir);
        let path = Self::history_path();
        let costs_path = Self::costs_path();
        let mut samples = VecDeque::new();
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines().rev().take(2000) {
                if let Ok(sample) = serde_json::from_str::<Sample>(line) {
                    samples.push_front(sample);
                }
            }
        }
        let costs = fs::read_to_string(&costs_path)
            .ok()
            .and_then(|text| serde_json::from_str::<HashMap<String, f64>>(&text).ok())
            .unwrap_or_default();
        History {
            samples,
            costs,
            path,
            costs_path,
            since_compact: 0,
        }
    }

    pub fn load_readonly() -> Self {
        let path = Self::history_path();
        let costs_path = Self::costs_path();
        let mut samples = VecDeque::new();
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines().rev().take(2000) {
                if let Ok(sample) = serde_json::from_str::<Sample>(line) {
                    samples.push_front(sample);
                }
            }
        }
        let costs = fs::read_to_string(&costs_path)
            .ok()
            .and_then(|text| serde_json::from_str::<HashMap<String, f64>>(&text).ok())
            .unwrap_or_default();
        History {
            samples,
            costs,
            path,
            costs_path,
            since_compact: 0,
        }
    }

    pub fn push(&mut self, sample: Sample) {
        self.samples.push_back(sample.clone());
        if self.samples.len() > 2000 {
            self.samples.pop_front();
        }
        self.since_compact += 1;
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(
                file,
                "{}",
                serde_json::to_string(&sample).unwrap_or_default()
            );
        }
        if self.since_compact >= 500 {
            self.compact();
        }
    }

    fn compact(&mut self) {
        let mut text = String::new();
        for sample in self.samples.iter().rev().take(2000) {
            text.push_str(&serde_json::to_string(sample).unwrap_or_default());
            text.push('\n');
        }
        let _ = fs::write(&self.path, text);
        self.since_compact = 0;
    }

    pub fn recent(&self, count: usize) -> Vec<Sample> {
        self.samples.iter().rev().take(count).cloned().collect()
    }

    pub fn series(&self, count: usize) -> Vec<Sample> {
        let mut values = self.recent(count);
        values.reverse();
        values
    }

    pub fn cost(&self, name: &str) -> Option<f64> {
        self.costs.get(name).copied()
    }

    pub fn set_cost(&mut self, name: String, cost: f64) {
        self.costs.insert(name, cost);
        if let Ok(text) = serde_json::to_string(&self.costs) {
            let _ = fs::write(&self.costs_path, text);
        }
    }
}

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_is_reasonable() {
        assert!(now_secs() > 1_700_000_000);
    }

    #[test]
    fn series_is_oldest_first() {
        let mut history = History {
            samples: VecDeque::new(),
            costs: HashMap::new(),
            path: PathBuf::from("/tmp/lightguard-test-history.jsonl"),
            costs_path: PathBuf::from("/tmp/lightguard-test-costs.json"),
            since_compact: 0,
        };
        for ts in 1..=3 {
            history.samples.push_back(Sample {
                ts,
                available_mb: 100,
                swap_pct: 0.0,
                psi_full: 0.0,
                top_name: String::new(),
                top_rss_mb: 0,
            });
        }
        let values = history.series(2);
        assert_eq!(values[0].ts, 2);
        assert_eq!(values[1].ts, 3);
    }
}
