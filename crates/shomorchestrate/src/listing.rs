//! Pipeline inventory for `shomorc list` and the shell menu.

use std::fs;
use std::path::PathBuf;

use anyhow::Result;

use crate::paths::{last_run_marker, list_pipelines};
use crate::pipeline::{load_file, Pipeline};

/// One pipeline as shown by `shomorc list`.
#[derive(Debug, Clone)]
pub struct PipelineInfo {
    pub name: String,
    pub path: PathBuf,
    pub steps: usize,
    /// Short kind list, e.g. `shomagent,quickyn,append`.
    pub kinds: String,
    /// Linked shomloop row when command is `shomorc run <name>`.
    pub schedule: Option<ScheduleLink>,
    /// Stamp of the last run dir, if any.
    pub last_run: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ScheduleLink {
    pub id: u32,
    pub frequency: String,
    pub enabled: bool,
    pub cron: String,
}

/// Load every pipeline under search dirs with schedule + last-run hints.
pub fn list_pipeline_info() -> Result<Vec<PipelineInfo>> {
    let loops = shomloop::list_runs().unwrap_or_default();
    let mut out = Vec::new();
    for (name, path) in list_pipelines()? {
        let (steps, kinds) = match load_file(&path) {
            Ok(pipe) => (pipe.step.len(), kinds_summary(&pipe)),
            Err(_) => (0, "?".into()),
        };
        let schedule = find_schedule(&loops, &name);
        let last_run = read_last_stamp(&name);
        out.push(PipelineInfo {
            name,
            path,
            steps,
            kinds,
            schedule,
            last_run,
        });
    }
    Ok(out)
}

fn kinds_summary(pipe: &Pipeline) -> String {
    let mut seen = Vec::new();
    for s in &pipe.step {
        let k = s.kind.as_str();
        if !seen.iter().any(|x: &&str| *x == k) {
            seen.push(k);
        }
    }
    seen.join(",")
}

fn find_schedule(runs: &[shomloop::PlannedRun], name: &str) -> Option<ScheduleLink> {
    let targets = [
        format!("shomorc run {name}"),
        format!("shomorchestrate run {name}"),
    ];
    runs.iter()
        .filter(|r| {
            let cmd = r.command.trim();
            targets.iter().any(|t| cmd == t || cmd.starts_with(&format!("{t} ")))
        })
        .min_by_key(|r| r.id)
        .map(|r| ScheduleLink {
            id: r.id,
            frequency: r.frequency.clone(),
            enabled: r.enabled,
            cron: r.cron.clone(),
        })
}

fn read_last_stamp(name: &str) -> Option<String> {
    let marker = last_run_marker(name);
    let dir = fs::read_to_string(marker).ok()?.trim().to_string();
    if dir.is_empty() {
        return None;
    }
    PathBuf::from(&dir)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .or(Some(dir))
}

/// Printable inventory, one pipeline per block (shomloop-list style).
pub fn format_list() -> Result<String> {
    let items = list_pipeline_info()?;
    if items.is_empty() {
        return Ok("no pipelines\n".into());
    }
    let mut lines = Vec::new();
    for p in &items {
        let sched = match &p.schedule {
            Some(s) => {
                let on = if s.enabled { "on" } else { "off" };
                format!("loop #{} {on} {} ({})", s.id, s.frequency, s.cron)
            }
            None => "unscheduled".into(),
        };
        let last = p.last_run.as_deref().unwrap_or("never");
        lines.push(format!(
            "{}  {} steps ({})  {sched}  last={last}",
            p.name, p.steps, p.kinds
        ));
        lines.push(format!("  {}", p.path.display()));
    }
    Ok(lines.join("\n") + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::parse_toml;
    use std::io::Write;

    #[test]
    fn kinds_from_sample() {
        let pipe = parse_toml(
            r#"
name = "x"
[[step]]
id = "a"
kind = "shomagent"
command = "web https://x"
[[step]]
id = "b"
kind = "quickyn"
question = "ok?"
"#,
        )
        .unwrap();
        assert_eq!(kinds_summary(&pipe), "shomagent,quickyn");
    }

    #[test]
    fn format_list_empty_home() {
        let tmp = std::env::temp_dir().join(format!("shomorc-list-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        std::env::set_var("SHOMORC_HOME", &tmp);
        // System + engram dirs may still contribute; just ensure no panic.
        let _ = format_list();
        let mut f = fs::File::create(tmp.join("demo.toml")).unwrap();
        write!(
            f,
            r#"
name = "demo"
[[step]]
id = "a"
kind = "shell"
command = "echo hi"
"#
        )
        .unwrap();
        let text = format_list().unwrap();
        assert!(text.contains("demo"), "{text}");
        assert!(text.contains("unscheduled") || text.contains("loop"), "{text}");
    }
}
