//! Search dirs, run logs, and user pipeline home.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};

/// User dir for SINE-written pipelines (`/engram/user/.shomorc` by default).
pub fn engram_shomorc_dir() -> PathBuf {
    PathBuf::from("/engram/user/.shomorc")
}

/// `$SHOMORC_HOME` or `$HOME/.shomorc` (or `/root/.shomorc`).
pub fn user_shomorc_dir() -> PathBuf {
    if let Ok(p) = std::env::var("SHOMORC_HOME") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    PathBuf::from(home).join(".shomorc")
}

pub fn system_shomorc_dir() -> PathBuf {
    PathBuf::from("/etc/shomsky/shomorc.d")
}

/// Directories searched by `list` / `run` / `check`, first match wins for names.
pub fn search_dirs() -> Vec<PathBuf> {
    vec![
        engram_shomorc_dir(),
        user_shomorc_dir(),
        system_shomorc_dir(),
    ]
}

/// Where run artifacts land under the user shomorc home.
pub fn runs_root() -> PathBuf {
    user_shomorc_dir().join("runs")
}

pub fn run_dir(name: &str, stamp: &str) -> PathBuf {
    runs_root().join(name).join(stamp)
}

pub fn last_run_marker(name: &str) -> PathBuf {
    runs_root().join(name).join("LAST")
}

pub fn now_stamp() -> String {
    // Prefer UTC-ish wall clock via date if available; fall back to unix secs.
    if let Ok(out) = std::process::Command::new("date")
        .args(["-u", "+%Y%m%dT%H%M%SZ"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}

/// List `(name, path)` for every `*.toml` under search dirs (later dirs skip duplicates).
pub fn list_pipelines() -> Result<Vec<(String, PathBuf)>> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for dir in search_dirs() {
        if !dir.is_dir() {
            continue;
        }
        let mut entries: Vec<_> = fs::read_dir(&dir)
            .with_context(|| format!("reading {}", dir.display()))?
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(|x| x == "toml")
                    .unwrap_or(false)
            })
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let path = e.path();
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("?")
                .to_string();
            if seen.insert(name.clone()) {
                out.push((name, path));
            }
        }
    }
    Ok(out)
}

/// Read the last run log text for a pipeline name, if any.
pub fn format_last_logs(name: Option<&str>) -> Result<String> {
    match name {
        Some(n) => {
            let marker = last_run_marker(n);
            if !marker.is_file() {
                return Ok(format!("no runs for '{n}'\n"));
            }
            let dir = fs::read_to_string(&marker)?.trim().to_string();
            let log = PathBuf::from(&dir).join("run.log");
            if log.is_file() {
                Ok(fs::read_to_string(&log)?)
            } else {
                Ok(format!("last run dir {dir} has no run.log\n"))
            }
        }
        None => {
            let root = runs_root();
            if !root.is_dir() {
                return Ok("no runs\n".into());
            }
            let mut chunks = Vec::new();
            let mut names: Vec<_> = fs::read_dir(&root)?
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            for n in names {
                chunks.push(format!("=== {n} ===\n{}", format_last_logs(Some(&n))?));
            }
            if chunks.is_empty() {
                Ok("no runs\n".into())
            } else {
                Ok(chunks.join("\n"))
            }
        }
    }
}

pub fn write_last_marker(name: &str, dir: &std::path::Path) -> Result<()> {
    let marker = last_run_marker(name);
    if let Some(parent) = marker.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&marker, format!("{}\n", dir.display()))?;
    Ok(())
}
