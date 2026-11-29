//! Pipeline TOML schema, load, save, and validation.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pipeline {
    pub name: String,
    #[serde(default = "default_workdir")]
    pub workdir: String,
    #[serde(default)]
    pub context: ContextCfg,
    #[serde(default)]
    pub retry: RetryCfg,
    pub step: Vec<Step>,
}

fn default_workdir() -> String {
    "/engram/user".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContextCfg {
    #[serde(default = "default_max_chars")]
    pub max_chars: usize,
    #[serde(default = "default_quickyn_chars")]
    pub quickyn_chars: usize,
}

impl Default for ContextCfg {
    fn default() -> Self {
        Self {
            max_chars: default_max_chars(),
            quickyn_chars: default_quickyn_chars(),
        }
    }
}

fn default_max_chars() -> usize {
    4000
}

fn default_quickyn_chars() -> usize {
    1000
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RetryCfg {
    #[serde(default = "default_tries")]
    pub tries: u32,
    #[serde(default = "default_backoff_secs")]
    pub backoff_secs: u64,
    #[serde(default = "default_backoff_cap_secs")]
    pub backoff_cap_secs: u64,
}

impl Default for RetryCfg {
    fn default() -> Self {
        Self {
            tries: default_tries(),
            backoff_secs: default_backoff_secs(),
            backoff_cap_secs: default_backoff_cap_secs(),
        }
    }
}

fn default_tries() -> u32 {
    3
}

fn default_backoff_secs() -> u64 {
    2
}

fn default_backoff_cap_secs() -> u64 {
    60
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Shell,
    Shomagent,
    Quickyn,
    Append,
}

impl StepKind {
    pub fn as_str(self) -> &'static str {
        match self {
            StepKind::Shell => "shell",
            StepKind::Shomagent => "shomagent",
            StepKind::Quickyn => "quickyn",
            StepKind::Append => "append",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "shell" => Ok(StepKind::Shell),
            "shomagent" => Ok(StepKind::Shomagent),
            "quickyn" => Ok(StepKind::Quickyn),
            "append" => Ok(StepKind::Append),
            other => bail!("unknown step kind '{other}' (shell|shomagent|quickyn|append)"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub id: String,
    pub kind: StepKind,
    #[serde(default = "default_when")]
    pub when: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub question: Option<String>,
    #[serde(default)]
    pub input: Vec<String>,
    #[serde(default)]
    pub src: Option<String>,
    #[serde(default)]
    pub dest: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
}

fn default_when() -> String {
    "always".to_string()
}

/// Build a pipeline from SINE / JSON args (defaults filled).
pub fn from_parts(
    name: &str,
    workdir: Option<&str>,
    steps: Vec<Step>,
) -> Result<Pipeline> {
    let pipe = Pipeline {
        name: name.trim().to_string(),
        workdir: workdir
            .unwrap_or("/engram/user")
            .trim()
            .to_string(),
        context: ContextCfg::default(),
        retry: RetryCfg::default(),
        step: steps,
    };
    validate(&pipe)?;
    Ok(pipe)
}

pub fn parse_toml(text: &str) -> Result<Pipeline> {
    let pipe: Pipeline = toml::from_str(text).context("parsing pipeline TOML")?;
    validate(&pipe)?;
    Ok(pipe)
}

pub fn load_file(path: &Path) -> Result<Pipeline> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("reading {}", path.display()))?;
    parse_toml(&text)
}

pub fn to_toml(pipe: &Pipeline) -> Result<String> {
    toml::to_string_pretty(pipe).context("serializing pipeline TOML")
}

pub fn save_file(path: &Path, pipe: &Pipeline) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let text = to_toml(pipe)?;
    fs::write(path, text).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

/// Validate ids, kinds, when-clauses, and `{step}` references.
pub fn validate(pipe: &Pipeline) -> Result<()> {
    if pipe.name.trim().is_empty() {
        bail!("pipeline name is empty");
    }
    if pipe.step.is_empty() {
        bail!("pipeline has no steps");
    }
    if pipe.retry.tries == 0 {
        bail!("retry.tries must be >= 1");
    }
    let mut seen = HashSet::new();
    let mut shomagent_ids = HashSet::new();
    for (i, step) in pipe.step.iter().enumerate() {
        if step.id.trim().is_empty() {
            bail!("step {} has empty id", i + 1);
        }
        if !seen.insert(step.id.clone()) {
            bail!("duplicate step id '{}'", step.id);
        }
        validate_when(&step.when, &seen, &step.id)?;
        match step.kind {
            StepKind::Shell | StepKind::Shomagent => {
                let cmd = step
                    .command
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        anyhow::anyhow!("step '{}': {} needs command", step.id, step.kind.as_str())
                    })?;
                for ref_id in brace_refs(cmd) {
                    if !shomagent_ids.contains(ref_id.as_str()) {
                        bail!(
                            "step '{}': {{{ref_id}}} must name an earlier shomagent step",
                            step.id
                        );
                    }
                }
                if step.kind == StepKind::Shomagent {
                    shomagent_ids.insert(step.id.clone());
                }
            }
            StepKind::Quickyn => {
                if step
                    .question
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_none()
                {
                    bail!("step '{}': quickyn needs question", step.id);
                }
                for inp in &step.input {
                    validate_input_ref(inp, &seen, &step.id)?;
                }
            }
            StepKind::Append => {
                if step
                    .dest
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_none()
                {
                    bail!("step '{}': append needs dest", step.id);
                }
            }
        }
    }
    Ok(())
}

fn validate_when(when: &str, seen: &HashSet<String>, step_id: &str) -> Result<()> {
    let when = when.trim();
    if when == "always" {
        return Ok(());
    }
    let Some((left, right)) = when.rsplit_once(':') else {
        bail!("step '{step_id}': when '{when}' — use always, <step>:yes, or <step>:no");
    };
    if right != "yes" && right != "no" {
        bail!("step '{step_id}': when '{when}' — use always, <step>:yes, or <step>:no");
    }
    if left == step_id {
        bail!("step '{step_id}': when cannot reference itself");
    }
    if !seen.contains(left) {
        bail!("step '{step_id}': when references unknown step '{left}'");
    }
    Ok(())
}

fn validate_input_ref(inp: &str, seen: &HashSet<String>, step_id: &str) -> Result<()> {
    let inp = inp.trim();
    if inp.starts_with("file:") {
        return Ok(());
    }
    if inp == "new_rows" {
        return Ok(());
    }
    if !seen.contains(inp) {
        bail!("step '{step_id}': input '{inp}' is not an earlier step id");
    }
    Ok(())
}

/// Collect `{name}` placeholders from a command string.
pub fn brace_refs(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = command;
    while let Some(start) = rest.find('{') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('}') else {
            break;
        };
        let name = rest[..end].trim();
        if !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            out.push(name.to_string());
        }
        rest = &rest[end + 1..];
    }
    out
}

/// Substitute `{id}` with the bound member id string.
pub fn bind_command(command: &str, binds: &std::collections::HashMap<String, u32>) -> String {
    let mut out = command.to_string();
    for (id, member) in binds {
        let needle = format!("{{{id}}}");
        out = out.replace(&needle, &member.to_string());
    }
    out
}

/// Human-readable summary for `shomorc check`.
pub fn format_check(pipe: &Pipeline, path: Option<&Path>) -> String {
    let mut lines = Vec::new();
    if let Some(p) = path {
        lines.push(format!("file: {}", p.display()));
    }
    lines.push(format!("name: {}", pipe.name));
    lines.push(format!("workdir: {}", pipe.workdir));
    lines.push(format!(
        "context: max_chars={} quickyn_chars={}",
        pipe.context.max_chars, pipe.context.quickyn_chars
    ));
    lines.push(format!(
        "retry: tries={} backoff={}s cap={}s",
        pipe.retry.tries, pipe.retry.backoff_secs, pipe.retry.backoff_cap_secs
    ));
    lines.push(format!("steps: {}", pipe.step.len()));
    for s in &pipe.step {
        let detail = match s.kind {
            StepKind::Shell | StepKind::Shomagent => s.command.clone().unwrap_or_default(),
            StepKind::Quickyn => s.question.clone().unwrap_or_default(),
            StepKind::Append => s.dest.clone().unwrap_or_default(),
        };
        lines.push(format!(
            "  - {} ({}) when={}  {}",
            s.id,
            s.kind.as_str(),
            s.when,
            detail
        ));
    }
    lines.join("\n")
}

/// Resolve a pipeline name or path to a file.
pub fn resolve_pipeline(name_or_path: &str, search_dirs: &[PathBuf]) -> Result<(PathBuf, Pipeline)> {
    let p = PathBuf::from(name_or_path);
    if p.extension().and_then(|e| e.to_str()) == Some("toml") || p.exists() {
        let pipe = load_file(&p)?;
        return Ok((p, pipe));
    }
    let filename = format!("{name_or_path}.toml");
    for dir in search_dirs {
        let candidate = dir.join(&filename);
        if candidate.is_file() {
            let pipe = load_file(&candidate)?;
            return Ok((candidate, pipe));
        }
    }
    bail!(
        "pipeline '{name_or_path}' not found (tried {}.toml under search dirs)",
        name_or_path
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Pipeline {
        parse_toml(
            r#"
name = "mts"
[[step]]
id = "open"
kind = "shomagent"
command = "web https://example.com"
[[step]]
id = "extract"
kind = "shomagent"
command = "ask {open} \"topics\""
[[step]]
id = "judge"
kind = "quickyn"
question = "new?"
input = ["extract", "file:mts_store.csv"]
[[step]]
id = "save"
kind = "append"
when = "judge:yes"
src = "new_rows"
dest = "mts_store.csv"
[[step]]
id = "close"
kind = "shomagent"
when = "always"
command = "stop {open}"
"#,
        )
        .unwrap()
    }

    #[test]
    fn validates_ok() {
        let p = sample();
        assert_eq!(p.step.len(), 5);
        assert_eq!(p.retry.tries, 3);
    }

    #[test]
    fn rejects_bad_brace() {
        let err = parse_toml(
            r#"
name = "x"
[[step]]
id = "a"
kind = "shomagent"
command = "ask {missing} hi"
"#,
        )
        .unwrap_err();
        assert!(err.to_string().contains("missing"));
    }

    #[test]
    fn rejects_unknown_kind() {
        let err = parse_toml(
            r#"
name = "x"
[[step]]
id = "a"
kind = "agent"
command = "hi"
"#,
        );
        assert!(err.is_err());
    }

    #[test]
    fn bind_replaces() {
        let mut m = std::collections::HashMap::new();
        m.insert("open".into(), 7u32);
        assert_eq!(bind_command("ask {open} hi", &m), "ask 7 hi");
    }

    #[test]
    fn roundtrip_toml() {
        let p = sample();
        let text = to_toml(&p).unwrap();
        let p2 = parse_toml(&text).unwrap();
        assert_eq!(p.name, p2.name);
        assert_eq!(p.step.len(), p2.step.len());
    }
}
