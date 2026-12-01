//! TTY splash, colored prompts, and system identity (`:sys` / `uname`).

use std::io::{self, IsTerminal, Write};

use crate::config::Config;
use crate::modes::Mode;

const CHARTER: &str = "agents · rust · native LLM in the shell";

/// Distro build version compiled from repo-root `VERSION` (ADR-0010).
const COMPILED_VERSION: &str = include_str!("../VERSION");

/// Product build version shown on the splash and in `:sys`.
///
/// `SHOMSKY_VERSION`, when set and non-empty, overrides the compiled file.
pub fn build_version() -> String {
    match std::env::var("SHOMSKY_VERSION") {
        Ok(ver) if !ver.trim().is_empty() => ver.trim().to_string(),
        _ => COMPILED_VERSION.trim().to_string(),
    }
}

/// SHOMSKY — both S letters use the tall Cool S. Also rasterized by
/// `matrix.rs` as the mask the digital rain crystallizes into.
pub const SPLASH_ART: &str = r#"
     ^-ADD PKG-: shominstall <thing2install>  ^    shomagent stop 1
    / \ -AGENTS-: shomagent  #lists active   / \   shomagent watch "<cwd>" --tell-me "..."
  /     \   shomagent readwrite fil.md     /     \ shomagent spawn "<cmd>"
/         \ shomagent ask 1 "facts.md"   /         \  shomagent refine idea <file> 
|    |    ||shomagent talk 1             |    |    || -NEW COMMAND- (begin with a comma) example: 
|    |    ||shomagent web <url>          |    |    || , show the five largest files
\    \    /   _   _     ___     __  __   \    \    /   _  __  __   __
 \    \  /   | | | |   / _ \   |  \/  |   \    \  /   | |/ /  \ \ / /
  \    \/    | |_| |  | | | |  | |\/| |    \    \/    | ' /    \ V /
  /\    \    |  _  |  | |_| |  | |  | |    /\    \    | . \     | |
 /  \    \   |_| |_|   \___/   |_|  |_|   /  \    \   |_|\_\    |_|
/    \    \shomagent web <url> -browser  /    \    \   -==  L I N U X  ==-
|    |    || -MODES- (agent, root, ... ) |    |    ||  -=  LLM + Shell  =-
|    |    || :mode agent = LLM assist    |    |    ||  -=  2 cool esses =-
\         /  :mode hallucination =       \         /   :menu      :help
 \       /          LLM dreams it's a CLI \       /    :splash    :sys
   \   /     :mode root = shell only        \   /      :quickyn   :chat
     v                    no LLM              v        :web :sine :edit
"#;

/// Whether we should paint splash / colors on this TTY.
pub fn splash_enabled() -> bool {
    if no_color() {
        return false;
    }
    io::stdout().is_terminal()
}

pub fn color_enabled() -> bool {
    #[cfg(test)]
    if let Some(forced) = FORCE_COLOR.with(|f| f.get()) {
        return forced;
    }
    if no_color() {
        return false;
    }
    io::stdout().is_terminal() && term_ok()
}

#[cfg(test)]
thread_local! {
    static FORCE_COLOR: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Test-only: pin [`color_enabled`] for this thread (`None` = detect as usual).
/// Snapshot tests use this so styled output does not depend on stdout being a TTY.
#[cfg(test)]
pub(crate) fn force_color(v: Option<bool>) {
    FORCE_COLOR.with(|f| f.set(v));
}

fn no_color() -> bool {
    match std::env::var("NO_COLOR") {
        Ok(v) if !v.is_empty() => true,
        _ => false,
    }
}

fn term_ok() -> bool {
    matches!(std::env::var("TERM"), Ok(t) if !t.is_empty() && t != "dumb")
}

/// ANSI mode color (cyan / magenta / yellow). Empty when color is off.
pub fn mode_color(mode: Mode) -> &'static str {
    if !color_enabled() {
        return "";
    }
    match mode {
        Mode::Agent => "\x1b[36m",         // cyan
        Mode::Hallucination => "\x1b[35m", // magenta
        Mode::Root => "\x1b[33m",          // yellow
    }
}

pub fn reset() -> &'static str {
    if color_enabled() {
        "\x1b[0m"
    } else {
        ""
    }
}

/// Working directory shown in the prompt.
/// Hallucination mode uses the virtual root `/virt` (never the real process cwd).
pub fn prompt_path(mode: Mode, cwd: &std::path::Path) -> String {
    match mode {
        Mode::Hallucination => "/virt".into(),
        Mode::Agent | Mode::Root => shorten_path(cwd, &mode.home_dir()),
    }
}

fn shorten_path(path: &std::path::Path, home: &std::path::Path) -> String {
    let path_str = path.to_string_lossy();
    let home_str = home.to_string_lossy();
    if path_str == home_str {
        return "~".into();
    }
    if let Some(rest) = path_str.strip_prefix(home_str.as_ref()) {
        if rest.starts_with('/') {
            return format!("~{rest}");
        }
    }
    path_str.into_owned()
}

/// Slim readline prompt: `halluc:/virt> ` with optional colored mode tag.
///
/// rustyline 15 measures ANSI escape width itself — do **not** wrap with
/// readline `\x01`/`\x02` ignore markers (those were shifting the cursor
/// several columns to the right of `>`).
/// ` [home]` or ` [engram]` on the agent prompt only.
/// Root and hallucination do not use the bind-mounted user workspace.
/// Missing or any value other than `home` is the engram workspace.
fn workspace_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Agent => match std::env::var("SHOMSKY_WORKDIR_KIND") {
            Ok(kind) if kind == "home" => " [home]",
            _ => " [engram]",
        },
        Mode::Hallucination | Mode::Root => "",
    }
}

pub fn prompt_string(mode: Mode, cwd: &std::path::Path) -> String {
    let tag = mode.prompt_tag();
    let path = prompt_path(mode, cwd);
    let label = workspace_label(mode);
    if color_enabled() {
        format!("{}{tag}{}:{path}{label}> ", mode_color(mode), reset())
    } else {
        format!("{tag}:{path}{label}> ")
    }
}

/// Big colored splash — TTY only. No-op otherwise.
pub fn print_splash(cfg: &Config) {
    if !splash_enabled() {
        return;
    }
    let accent = if color_enabled() { "\x1b[32m" } else { "" }; // green
    let dim = if color_enabled() { "\x1b[2m" } else { "" };
    let bold = if color_enabled() { "\x1b[1m" } else { "" };
    let r = reset();
    let mode_c = mode_color(cfg.mode);

    // The rain reveals the art in place and leaves the cursor exactly where the
    // static write below would have; only print the art ourselves if it didn't.
    let drawn = crate::matrix::play(accent);

    let mut out = io::stdout().lock();
    if !drawn {
        let _ = writeln!(out, "{accent}{SPLASH_ART}{r}");
    }
    let _ = writeln!(out, "  {bold}Shomsky Linux{r}  {dim}{CHARTER}{r}");
    let _ = writeln!(
        out,
        "  {dim}mode{r} {mode_c}{}{r}  {dim}·  :menu  ·  :help  ·  :splash  ·  :sys{r}",
        cfg.mode.prompt_tag()
    );
    let _ = writeln!(out, "  {dim}Build:{}{r}", build_version());
    let _ = writeln!(out);
    let _ = out.flush();
}

/// Compact post-ready line after the loading bar finishes.
pub fn print_ready_line(cfg: &Config, secs: u64, cwd: &std::path::Path) {
    if !splash_enabled() {
        println!("model ready ({secs}s)");
        return;
    }
    let dim = if color_enabled() { "\x1b[2m" } else { "" };
    let r = reset();
    let mode_c = mode_color(cfg.mode);
    println!(
        "  ready ({secs}s)  {mode_c}{}{r}:{path}  {dim}:menu · :help · :splash · :sys{r}",
        cfg.mode.prompt_tag(),
        path = prompt_path(cfg.mode, cwd)
    );
    println!();
}

/// Identity dump for `:sys` / `uname` (always prints; no TTY gate).
pub fn print_sys(cfg: &Config, cwd: &std::path::Path) {
    println!("Shomsky Linux  engram-shell");
    println!("{CHARTER}");
    let info = crate::config::lookup_model_info(&cfg.model_alias);
    let model_name = info
        .as_ref()
        .map(|i| i.filename.clone())
        .filter(|s| !s.is_empty())
        .or_else(|| crate::config::active_model_filename(&cfg.model_alias));
    match model_name {
        Some(name) => println!(
            "mode={}  model={}  model_name={}  tools={}",
            cfg.mode,
            cfg.model_alias,
            name,
            cfg.tool_style.as_str()
        ),
        None => println!(
            "mode={}  model={}  tools={}",
            cfg.mode,
            cfg.model_alias,
            cfg.tool_style.as_str()
        ),
    }
    if let Some(desc) = info.as_ref().filter(|i| !i.description.is_empty()) {
        println!("model_desc={}", desc.description);
    }
    println!("llm={}  model_id={}", cfg.llm_url, cfg.llm_model);
    println!(
        "host={}  path={}  context={}",
        cfg.hostname,
        prompt_path(cfg.mode, cwd),
        cfg.max_context_messages
    );
    println!("version={}", build_version());
}

/// True when the line is a local identity query (`uname`, `uname -a`, …).
pub fn is_sys_command(line: &str) -> bool {
    let t = line.trim();
    t == "uname" || t == "uname -a" || t == "uname -all" || t.starts_with("uname ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_has_mode_and_virt_path() {
        // Force no color so the string is stable in CI.
        std::env::set_var("NO_COLOR", "1");
        let p = prompt_string(Mode::Hallucination, std::path::Path::new("/tmp"));
        assert_eq!(p, "halluc:/virt> ");
        // No readline ignore markers (they break rustyline cursor column).
        assert!(!p.as_bytes().contains(&0x01));
        assert!(!p.as_bytes().contains(&0x02));
    }

    #[test]
    fn prompt_shortens_mode_home_to_tilde() {
        let _guard = crate::modes::engram_env_lock();
        let prev_home = std::env::var_os("ENGRAM_USER_DIR");
        std::env::set_var("ENGRAM_USER_DIR", "/engram/user");
        std::env::set_var("NO_COLOR", "1");
        std::env::remove_var("SHOMSKY_WORKDIR_KIND");
        assert_eq!(
            prompt_string(Mode::Agent, std::path::Path::new("/engram/user")),
            "agent:~ [engram]> "
        );
        assert_eq!(
            prompt_string(Mode::Root, std::path::Path::new("/root")),
            "root:~> "
        );
        assert_eq!(
            prompt_string(Mode::Agent, std::path::Path::new("/engram/user/work")),
            "agent:~/work [engram]> "
        );
        std::env::set_var("SHOMSKY_WORKDIR_KIND", "engram");
        assert_eq!(
            prompt_string(Mode::Agent, std::path::Path::new("/engram/user")),
            "agent:~ [engram]> "
        );
        std::env::set_var("SHOMSKY_WORKDIR_KIND", "other");
        assert_eq!(
            prompt_string(Mode::Root, std::path::Path::new("/root/src")),
            "root:~/src> "
        );
        match prev_home {
            Some(v) => std::env::set_var("ENGRAM_USER_DIR", v),
            None => std::env::remove_var("ENGRAM_USER_DIR"),
        }
    }

    #[test]
    fn prompt_labels_host_home() {
        let _guard = crate::modes::engram_env_lock();
        let prev_home = std::env::var_os("ENGRAM_USER_DIR");
        std::env::set_var("ENGRAM_USER_DIR", "/engram/user");
        std::env::set_var("NO_COLOR", "1");
        std::env::set_var("SHOMSKY_WORKDIR_KIND", "home");
        assert_eq!(
            prompt_string(Mode::Agent, std::path::Path::new("/engram/user")),
            "agent:~ [home]> "
        );
        assert_eq!(
            prompt_string(Mode::Agent, std::path::Path::new("/engram/user/src")),
            "agent:~/src [home]> "
        );
        assert_eq!(
            prompt_string(Mode::Root, std::path::Path::new("/root")),
            "root:~> "
        );
        // Hallucination ignores the workspace kind.
        assert_eq!(
            prompt_string(Mode::Hallucination, std::path::Path::new("/tmp")),
            "halluc:/virt> "
        );
        std::env::remove_var("SHOMSKY_WORKDIR_KIND");
        match prev_home {
            Some(v) => std::env::set_var("ENGRAM_USER_DIR", v),
            None => std::env::remove_var("ENGRAM_USER_DIR"),
        }
    }

    #[test]
    fn uname_is_sys_command() {
        assert!(is_sys_command("uname"));
        assert!(is_sys_command("uname -a"));
        assert!(!is_sys_command("unamex"));
        assert!(!is_sys_command("echo uname"));
    }

    #[test]
    fn build_version_uses_compiled_fallback() {
        let _guard = crate::modes::engram_env_lock();
        let prev = std::env::var_os("SHOMSKY_VERSION");
        std::env::remove_var("SHOMSKY_VERSION");
        let v = build_version();
        assert_eq!(v, COMPILED_VERSION.trim());
        let parts: Vec<&str> = v.split('.').collect();
        assert_eq!(
            parts.len(),
            3,
            "compiled VERSION must be MAJOR.MINOR.PATCH, got {v}"
        );
        assert!(
            parts
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())),
            "compiled VERSION must be MAJOR.MINOR.PATCH, got {v}"
        );
        match prev {
            Some(val) => std::env::set_var("SHOMSKY_VERSION", val),
            None => std::env::remove_var("SHOMSKY_VERSION"),
        }
    }

    #[test]
    fn build_version_env_override() {
        let _guard = crate::modes::engram_env_lock();
        let prev = std::env::var_os("SHOMSKY_VERSION");
        std::env::set_var("SHOMSKY_VERSION", "9.9.9");
        assert_eq!(build_version(), "9.9.9");
        std::env::set_var("SHOMSKY_VERSION", "  8.1.0  ");
        assert_eq!(build_version(), "8.1.0");
        std::env::set_var("SHOMSKY_VERSION", "");
        assert_eq!(build_version(), COMPILED_VERSION.trim());
        match prev {
            Some(val) => std::env::set_var("SHOMSKY_VERSION", val),
            None => std::env::remove_var("SHOMSKY_VERSION"),
        }
    }
}
