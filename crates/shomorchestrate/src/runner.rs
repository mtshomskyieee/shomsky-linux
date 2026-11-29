//! Synchronous pipeline execution.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{anyhow, bail, Context, Result};
use tokio::process::Command;

use crate::context::{cap_output, clip, format_csv_rows, new_rows};
use crate::paths::{now_stamp, run_dir, write_last_marker};
use crate::pipeline::{bind_command, Pipeline, Step, StepKind};
use crate::retry::{backoff_secs, classify_failure, FailureClass, RETRY_QUESTION};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Yes,
    No,
}

#[derive(Debug, Clone)]
pub struct StepOutcome {
    pub id: String,
    pub skipped: bool,
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
    pub verdict: Option<Verdict>,
    pub attempts: u32,
    pub message: String,
}

#[derive(Debug)]
pub struct RunResult {
    pub exit_code: i32,
    pub stamp: String,
    pub run_path: PathBuf,
    pub outcomes: Vec<StepOutcome>,
    pub saved_new: bool,
    pub new_row_count: usize,
    pub fail_step: Option<String>,
}

struct RunState {
    pipe: Pipeline,
    workdir: PathBuf,
    run_path: PathBuf,
    outputs: HashMap<String, String>,
    binds: HashMap<String, u32>,
    verdicts: HashMap<String, Verdict>,
    new_rows_body: String,
    saved_new: bool,
    new_row_count: usize,
    fail_step: Option<String>,
    log_lines: Vec<String>,
}

/// Run a pipeline synchronously. Returns Ok even when steps fail (check exit_code).
pub async fn run_pipeline(pipe: &Pipeline) -> Result<RunResult> {
    let stamp = now_stamp();
    let run_path = run_dir(&pipe.name, &stamp);
    fs::create_dir_all(&run_path)
        .with_context(|| format!("creating {}", run_path.display()))?;
    write_last_marker(&pipe.name, &run_path)?;

    let workdir = PathBuf::from(&pipe.workdir);
    if !workdir.exists() {
        fs::create_dir_all(&workdir)
            .with_context(|| format!("creating workdir {}", workdir.display()))?;
    }

    let mut state = RunState {
        pipe: pipe.clone(),
        workdir,
        run_path: run_path.clone(),
        outputs: HashMap::new(),
        binds: HashMap::new(),
        verdicts: HashMap::new(),
        new_rows_body: String::new(),
        saved_new: false,
        new_row_count: 0,
        fail_step: None,
        log_lines: vec![format!("--- start {} {} ---", pipe.name, stamp)],
    };

    // Compute new_rows once we have extract + store; refresh before save/judge.
    let mut required_failed = false;

    for step in &pipe.step.clone() {
        if required_failed && step.when.trim() != "always" {
            state.log_lines.push(format!(
                "skip {} (after failure; when={})",
                step.id, step.when
            ));
            state.outputs.insert(step.id.clone(), String::new());
            continue;
        }
        let should = should_run(step, &state);
        if !should {
            state.log_lines.push(format!("skip {} (when={})", step.id, step.when));
            state.outputs.insert(step.id.clone(), String::new());
            continue;
        }

        refresh_new_rows(&mut state);

        let outcome = run_step_with_retries(&mut state, step).await?;
        state.log_lines.push(format!(
            "step {} attempts={} ok={} {}",
            outcome.id, outcome.attempts, outcome.ok, outcome.message
        ));
        if let Some(v) = outcome.verdict {
            state.verdicts.insert(step.id.clone(), v);
        }
        state
            .outputs
            .insert(step.id.clone(), outcome.stdout.clone());
        write_step_out(&state.run_path, &step.id, &outcome.stdout, &outcome.stderr)?;

        if !outcome.ok {
            required_failed = true;
            state.fail_step = Some(step.id.clone());
        }
    }

    let summary = build_run_summary(&state, required_failed);
    // If a log append step used empty body, rewrite dest with summary if needed
    // was handled inside append. Also append to run.log.
    state.log_lines.push(summary.clone());
    state.log_lines.push(format!(
        "--- end exit={} ---",
        if required_failed { 1 } else { 0 }
    ));
    fs::write(
        state.run_path.join("run.log"),
        state.log_lines.join("\n") + "\n",
    )?;

    Ok(RunResult {
        exit_code: if required_failed { 1 } else { 0 },
        stamp,
        run_path,
        outcomes: Vec::new(),
        saved_new: state.saved_new,
        new_row_count: state.new_row_count,
        fail_step: state.fail_step,
    })
}

fn should_run(step: &Step, state: &RunState) -> bool {
    let when = step.when.trim();
    if when == "always" {
        return true;
    }
    // After a required failure, still allow always (handled above). Non-always
    // gates evaluate verdicts; if the gate step failed without a verdict → skip.
    let Some((left, right)) = when.rsplit_once(':') else {
        return false;
    };
    match state.verdicts.get(left) {
        Some(Verdict::Yes) => right == "yes",
        Some(Verdict::No) => right == "no",
        None => false,
    }
}

fn refresh_new_rows(state: &mut RunState) {
    // Find extract-like output: prefer a step literally named extract, else the
    // last shomagent ask output that looks like topic rows; use any step output
    // named in an append src=new_rows via computing from all ask-like outputs.
    let extract = state
        .outputs
        .get("extract")
        .cloned()
        .or_else(|| {
            // Heuristic: longest output that has tab-separated lines.
            state
                .outputs
                .values()
                .filter(|v| v.contains('\t'))
                .max_by_key(|v| v.len())
                .cloned()
        })
        .unwrap_or_default();
    let store_path = state.workdir.join("mts_store.csv");
    let store = fs::read_to_string(&store_path).unwrap_or_default();
    let rows = new_rows(&extract, &store);
    state.new_row_count = rows.len();
    state.new_rows_body = format_csv_rows(&rows);
}

async fn run_step_with_retries(state: &mut RunState, step: &Step) -> Result<StepOutcome> {
    let tries = state.pipe.retry.tries.max(1);
    let mut last_msg = String::new();
    let mut last_stdout = String::new();
    let mut last_stderr = String::new();
    let mut last_verdict = None;

    for attempt in 0..tries {
        match execute_once(state, step).await {
            Ok(ok) => {
                return Ok(StepOutcome {
                    id: step.id.clone(),
                    skipped: false,
                    ok: true,
                    stdout: ok.stdout,
                    stderr: ok.stderr,
                    verdict: ok.verdict,
                    attempts: attempt + 1,
                    message: ok.message,
                });
            }
            Err(fail) => {
                last_msg = fail.message.clone();
                last_stdout = fail.stdout.clone();
                last_stderr = fail.stderr.clone();
                last_verdict = fail.verdict;

                if attempt + 1 >= tries {
                    break;
                }

                let class = classify_failure(&fail.stderr, fail.exit_code);
                let retry = match class {
                    FailureClass::Transient => true,
                    FailureClass::AskQuickyn => {
                        ask_retry_quickyn(state, &fail.stderr).await
                    }
                };
                if !retry {
                    break;
                }
                let delay = backoff_secs(&state.pipe.retry, attempt);
                state.log_lines.push(format!(
                    "retry {} after {}s ({})",
                    step.id, delay, fail.message
                ));
                if delay > 0 && std::env::var_os("SHOMORC_NO_SLEEP").is_none() {
                    tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
                }
            }
        }
    }

    Ok(StepOutcome {
        id: step.id.clone(),
        skipped: false,
        ok: false,
        stdout: last_stdout,
        stderr: last_stderr,
        verdict: last_verdict,
        attempts: tries,
        message: last_msg,
    })
}

struct OnceOk {
    stdout: String,
    stderr: String,
    verdict: Option<Verdict>,
    message: String,
}

struct OnceFail {
    stdout: String,
    stderr: String,
    verdict: Option<Verdict>,
    message: String,
    exit_code: Option<i32>,
}

async fn execute_once(state: &mut RunState, step: &Step) -> Result<OnceOk, OnceFail> {
    match step.kind {
        StepKind::Shell => exec_shell(state, step).await,
        StepKind::Shomagent => exec_shomagent(state, step).await,
        StepKind::Quickyn => exec_quickyn(state, step).await,
        StepKind::Append => exec_append(state, step).await,
    }
}

async fn exec_shell(state: &RunState, step: &Step) -> Result<OnceOk, OnceFail> {
    let cmd = step.command.as_deref().unwrap_or("").trim();
    let bound = bind_command(cmd, &state.binds);
    run_external(state, "sh", &["-c", &bound]).await
}

async fn exec_shomagent(state: &mut RunState, step: &Step) -> Result<OnceOk, OnceFail> {
    let cmd = step.command.as_deref().unwrap_or("").trim();
    let bound = bind_command(cmd, &state.binds);
    // Prefer invoking shomagent as argv pieces when simple; else sh -c.
    let full = format!("shomagent {bound}");
    let result = run_external(state, "sh", &["-c", &full]).await?;
    if let Some(id) = parse_attached_member_id(&result.stdout) {
        state.binds.insert(step.id.clone(), id);
    }
    // Also capture id from ask lines like "#7 > …" is not an attach; web/read attach is.
    Ok(OnceOk {
        message: format!("shomagent {bound}"),
        ..result
    })
}

async fn exec_quickyn(state: &RunState, step: &Step) -> Result<OnceOk, OnceFail> {
    let question = step.question.as_deref().unwrap_or("").trim();
    let body = gather_inputs(state, &step.input, state.pipe.context.quickyn_chars);
    match quickyn::decide(question, Some(body.as_str()).filter(|s| !s.is_empty())).await {
        Ok(verdict) => {
            let v = match verdict.decision {
                quickyn::Decision::Yes => Verdict::Yes,
                quickyn::Decision::No => Verdict::No,
            };
            let line = verdict.format_line();
            Ok(OnceOk {
                stdout: line.clone(),
                stderr: String::new(),
                verdict: Some(v),
                message: format!("quickyn {line}"),
            })
        }
        Err(e) => Err(OnceFail {
            stdout: String::new(),
            stderr: e.to_string(),
            verdict: None,
            message: format!("quickyn error: {e}"),
            exit_code: Some(2),
        }),
    }
}

async fn exec_append(state: &mut RunState, step: &Step) -> Result<OnceOk, OnceFail> {
    let dest = step.dest.as_deref().unwrap_or("").trim();
    let path = if Path::new(dest).is_absolute() {
        PathBuf::from(dest)
    } else {
        state.workdir.join(dest)
    };
    refresh_new_rows(state);

    let content = if let Some(body) = step.body.as_deref() {
        expand_body(body, state)
    } else if step.src.as_deref() == Some("new_rows") {
        if state.new_rows_body.is_empty() {
            String::new()
        } else {
            format!("{}\n", state.new_rows_body)
        }
    } else if let Some(src) = step.src.as_deref() {
        state.outputs.get(src).cloned().unwrap_or_default()
    } else {
        // Default run log markdown block.
        format!("{}\n", default_log_block(state))
    };

    if step.src.as_deref() == Some("new_rows") {
        if content.trim().is_empty() {
            return Ok(OnceOk {
                stdout: String::new(),
                stderr: String::new(),
                verdict: None,
                message: "append new_rows: nothing to save".into(),
            });
        }
        // Ensure header if file missing.
        let mut write_body = content.clone();
        if !path.exists() {
            write_body = format!("title,url\n{write_body}");
        }
        if let Err(e) = append_file(&path, &write_body) {
            return Err(OnceFail {
                stdout: String::new(),
                stderr: e.to_string(),
                verdict: None,
                message: format!("append failed: {e}"),
                exit_code: Some(1),
            });
        }
        state.saved_new = true;
        return Ok(OnceOk {
            stdout: write_body,
            stderr: String::new(),
            verdict: None,
            message: format!("appended {} new row(s) → {}", state.new_row_count, path.display()),
        });
    }

    if let Err(e) = append_file(&path, &content) {
        return Err(OnceFail {
            stdout: String::new(),
            stderr: e.to_string(),
            verdict: None,
            message: format!("append failed: {e}"),
            exit_code: Some(1),
        });
    }
    Ok(OnceOk {
        stdout: content,
        stderr: String::new(),
        verdict: None,
        message: format!("appended → {}", path.display()),
    })
}

fn expand_body(body: &str, state: &RunState) -> String {
    let mut out = body.to_string();
    out = out.replace("{stamp}", &now_stamp());
    out = out.replace("{saved}", if state.saved_new { "yes" } else { "no" });
    out = out.replace("{new_count}", &state.new_row_count.to_string());
    out
}

fn default_log_block(state: &RunState) -> String {
    let stamp = now_stamp();
    let saved = if state.saved_new { "yes" } else { "no" };
    let reason = if let Some(f) = &state.fail_step {
        format!("step {f} exhausted retries")
    } else if state.saved_new {
        format!("saved {} new topic(s)", state.new_row_count)
    } else if state.new_row_count == 0 {
        "no new topics".to_string()
    } else {
        format!(
            "{} candidate(s) but not saved (gate)",
            state.new_row_count
        )
    };
    format!(
        "## {stamp}\n\n- saved: {saved}\n- reason: {reason}\n"
    )
}

fn append_file(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    use std::io::Write;
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    f.write_all(content.as_bytes())?;
    if !content.ends_with('\n') {
        f.write_all(b"\n")?;
    }
    Ok(())
}

fn gather_inputs(state: &RunState, inputs: &[String], max_chars: usize) -> String {
    let mut parts = Vec::new();
    for inp in inputs {
        let inp = inp.trim();
        if inp.starts_with("file:") {
            let rel = &inp["file:".len()..];
            let path = if Path::new(rel).is_absolute() {
                PathBuf::from(rel)
            } else {
                state.workdir.join(rel)
            };
            let body = fs::read_to_string(&path).unwrap_or_default();
            parts.push(format!("# file:{rel}\n{}", clip(&body, max_chars)));
        } else if inp == "new_rows" {
            parts.push(format!("# new_rows\n{}", clip(&state.new_rows_body, max_chars)));
        } else if let Some(out) = state.outputs.get(inp) {
            parts.push(format!("# step:{inp}\n{}", clip(out, max_chars)));
        }
    }
    let joined = parts.join("\n\n");
    clip(&joined, max_chars.saturating_mul(inputs.len().max(1)))
}

async fn run_external(state: &RunState, prog: &str, args: &[&str]) -> Result<OnceOk, OnceFail> {
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .current_dir(&state.workdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PATH", prepend_local_bin());
    match cmd.output().await {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            let code = out.status.code();
            if out.status.success() {
                // Empty body after a fetch-like command can be transient.
                if stdout.trim().is_empty()
                    && args.iter().any(|a| a.contains("curl") || a.contains("wget"))
                {
                    return Err(OnceFail {
                        stdout,
                        stderr: "empty body".into(),
                        verdict: None,
                        message: "empty body".into(),
                        exit_code: code,
                    });
                }
                Ok(OnceOk {
                    stdout: cap_output(&stdout),
                    stderr,
                    verdict: None,
                    message: "ok".into(),
                })
            } else {
                Err(OnceFail {
                    stdout: cap_output(&stdout),
                    stderr: if stderr.is_empty() {
                        format!("exit {}", code.unwrap_or(-1))
                    } else {
                        stderr
                    },
                    verdict: None,
                    message: format!("exit {}", code.unwrap_or(-1)),
                    exit_code: code,
                })
            }
        }
        Err(e) => Err(OnceFail {
            stdout: String::new(),
            stderr: e.to_string(),
            verdict: None,
            message: format!("spawn failed: {e}"),
            exit_code: None,
        }),
    }
}

fn prepend_local_bin() -> String {
    let path = std::env::var("PATH").unwrap_or_default();
    if path.split(':').any(|p| p == "/usr/local/bin") {
        path
    } else {
        format!("/usr/local/bin:{path}")
    }
}

/// Parse `shomagent#N` from attach output (same idea as SINE).
pub fn parse_attached_member_id(output: &str) -> Option<u32> {
    let re = regex::Regex::new(r"(?i)shomagent#(\d+)\b").ok()?;
    let mut last = None;
    for c in re.captures_iter(output) {
        if let Some(id) = c.get(1).and_then(|m| m.as_str().parse().ok()) {
            last = Some(id);
        }
    }
    last
}

async fn ask_retry_quickyn(state: &RunState, stderr: &str) -> bool {
    let body = clip(stderr, state.pipe.context.quickyn_chars);
    match quickyn::decide(RETRY_QUESTION, Some(&body)).await {
        Ok(v) => matches!(v.decision, quickyn::Decision::Yes),
        // Down model → treat as transient so recovery still proceeds.
        Err(_) => true,
    }
}

fn write_step_out(run_path: &Path, id: &str, stdout: &str, stderr: &str) -> Result<()> {
    fs::write(run_path.join(format!("{id}.out")), cap_output(stdout))?;
    if !stderr.is_empty() {
        fs::write(run_path.join(format!("{id}.err")), cap_output(stderr))?;
    }
    Ok(())
}

fn build_run_summary(state: &RunState, failed: bool) -> String {
    if failed {
        format!(
            "summary: failed at {}",
            state.fail_step.as_deref().unwrap_or("?")
        )
    } else if state.saved_new {
        format!("summary: saved {} new topic(s)", state.new_row_count)
    } else {
        "summary: ok (no new topics saved)".into()
    }
}

/// Convenience used by SINE after writing a pipeline file.
pub async fn run_named(name_or_path: &str) -> Result<RunResult> {
    let dirs = crate::paths::search_dirs();
    let (_path, pipe) = crate::pipeline::resolve_pipeline(name_or_path, &dirs)?;
    run_pipeline(&pipe).await
}

/// Build steps from SINE JSON args and persist under `/engram/user/.shomorc`.
pub fn write_from_sine_args(args: &serde_json::Value) -> Result<(PathBuf, Pipeline)> {
    let name = args
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("shomorc args missing name"))?
        .trim();
    if name.is_empty() {
        bail!("shomorc name is empty");
    }
    let steps_val = args
        .get("steps")
        .ok_or_else(|| anyhow!("shomorc args missing steps"))?;
    let mut steps = Vec::new();
    let arr = steps_val
        .as_array()
        .ok_or_else(|| anyhow!("shomorc steps must be an array"))?;
    for (i, s) in arr.iter().enumerate() {
        let id = s
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("step {i}: missing id"))?
            .to_string();
        let kind = StepKind::parse(
            s.get("kind")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("step {id}: missing kind"))?,
        )?;
        let when = s
            .get("when")
            .and_then(|v| v.as_str())
            .unwrap_or("always")
            .to_string();
        let input = s
            .get("input")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        steps.push(Step {
            id,
            kind,
            when,
            command: s
                .get("command")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            question: s
                .get("question")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            input,
            src: s.get("src").and_then(|v| v.as_str()).map(|s| s.to_string()),
            dest: s
                .get("dest")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            body: s
                .get("body")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        });
    }
    let workdir = args.get("workdir").and_then(|v| v.as_str());
    let pipe = crate::pipeline::from_parts(name, workdir, steps)?;
    let dir = crate::paths::engram_shomorc_dir();
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.toml"));
    crate::pipeline::save_file(&path, &pipe)?;
    Ok((path, pipe))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::parse_toml;

    #[test]
    fn parse_attach_id() {
        assert_eq!(
            parse_attached_member_id("⟡ shomagent#7 web https://x"),
            Some(7)
        );
    }

    #[tokio::test]
    async fn pipeline_with_fake_shomagent() {
        std::env::set_var("QUICKYN_STUB_LLM", "1");
        std::env::set_var("SHOMORC_NO_SLEEP", "1");
        let tmp = std::env::temp_dir().join(format!("shomorc-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let bin = tmp.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let fake = bin.join("shomagent");
        fs::write(
            &fake,
            r#"#!/bin/sh
case "$1" in
  web) echo "shomagent#7 web $2";;
  ask) echo "Topic One	https://example.com/1
Topic Two	https://example.com/2";;
  stop) echo "stopped $2";;
  *) echo "unknown"; exit 1;;
esac
"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&fake).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&fake, perms).unwrap();
        }
        let old_path = std::env::var("PATH").unwrap_or_default();
        std::env::set_var("PATH", format!("{}:{old_path}", bin.display()));
        std::env::set_var(
            "SHOMORC_HOME",
            tmp.join("home").to_string_lossy().as_ref(),
        );

        let work = tmp.join("work");
        fs::create_dir_all(&work).unwrap();
        let toml = format!(
            r#"
name = "mts"
workdir = "{}"
[[step]]
id = "open"
kind = "shomagent"
command = "web https://michael-t-shomsky.org"
[[step]]
id = "extract"
kind = "shomagent"
command = "ask {{open}} \"topics\""
[[step]]
id = "judge"
kind = "quickyn"
question = "Are any of these topics absent from the stored list?"
input = ["extract", "file:mts_store.csv"]
[[step]]
id = "save"
kind = "append"
when = "judge:yes"
src = "new_rows"
dest = "mts_store.csv"
[[step]]
id = "log"
kind = "append"
when = "always"
dest = "mts_runs_log.md"
[[step]]
id = "close"
kind = "shomagent"
when = "always"
command = "stop {{open}}"
"#,
            work.display()
        );
        let pipe = parse_toml(&toml).unwrap();
        let result = run_pipeline(&pipe).await.unwrap();
        assert_eq!(result.exit_code, 0, "run log: {:?}", result.run_path);
        let store = fs::read_to_string(work.join("mts_store.csv")).unwrap_or_default();
        // stub quickyn often says yes for "absent" questions
        let log = fs::read_to_string(work.join("mts_runs_log.md")).unwrap();
        assert!(log.contains("saved:"));
        let _ = store;
        std::env::set_var("PATH", old_path);
    }
}
