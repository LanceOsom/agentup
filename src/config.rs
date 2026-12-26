//! Settings and state, both as small line-based files.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub idle_minutes: u64,
    pub interval_hours: u64,
    pub disabled: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            idle_minutes: 10,
            interval_hours: 24,
            disabled: Vec::new(),
        }
    }
}

impl Config {
    /// Unknown keys and bad values are errors: a typo must not loosen anything.
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut c = Config::default();
        for (n, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = || format!("config line {}: {line}", n + 1);
            let (k, v) = line.split_once('=').ok_or_else(bad)?;
            let v = v.trim();
            match k.trim() {
                "idle_minutes" => c.idle_minutes = v.parse().map_err(|_| bad())?,
                "interval_hours" => {
                    c.interval_hours = v.parse().ok().filter(|h| *h >= 1).ok_or_else(bad)?
                }
                "disable" => c.disabled.extend(
                    v.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                ),
                _ => return Err(bad()),
            }
        }
        Ok(c)
    }

    pub fn load(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("cannot read config: {e}")),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub checked_at: u64,
    pub version: String,
    pub failures: u32,
    /// Non-empty stops all updates of this copy until `agentup clear`.
    pub quarantine: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct State(pub BTreeMap<String, Entry>);

impl State {
    pub fn parse(text: &str) -> Result<State, String> {
        let mut s = State::default();
        for line in text.lines().filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.split('\t').collect();
            let bad = || "state file is damaged".to_string();
            if f.len() != 5 {
                return Err(bad());
            }
            s.0.insert(
                f[0].to_string(),
                Entry {
                    checked_at: f[1].parse().map_err(|_| bad())?,
                    version: f[2].to_string(),
                    failures: f[3].parse().map_err(|_| bad())?,
                    quarantine: f[4].to_string(),
                },
            );
        }
        Ok(s)
    }

    /// A damaged file is an error, never an empty state: that would drop quarantines.
    pub fn load(path: &Path) -> Result<State, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => State::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(format!("cannot read state: {e}")),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut text = String::new();
        for (id, e) in &self.0 {
            let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
            text.push_str(&format!(
                "{id}\t{}\t{}\t{}\t{}\n",
                e.checked_at,
                clean(&e.version),
                e.failures,
                clean(&e.quarantine)
            ));
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }
}
