//! `:avatar` — import a PNG/JPEG as a SINE avatar (ADR-0018).
//!
//! The shell never decodes images. It asks the `shomsky-avatar` executable to
//! render a **cutout** (backdrop removed) and a **card** (whole picture),
//! shows both side by side with the cutout's confidence, lets you pick one and
//! a name, then runs `shomsky-avatar import`. Results land in
//! `$ENGRAM_USER_DIR/.avatars/<name>/` and show up in `:menu` → Theme.
//!
//! ```text
//! ┌ import avatar ── cat.png ─────────────────────────────────────┐
//! │ cutout confidence: high · clean backdrop, single subject      │
//! ├──────────────────────────────┬────────────────────────────────┤
//! │ ▸ cutout (recommended)       │   card                         │
//! │          ▄▄██▄▄              │      ████████████████          │
//! │        …                     │      …                         │
//! ├──────────────────────────────┴────────────────────────────────┤
//! │ name: cat▏                                                    │
//! └───────────────────────────────────────────────────────────────┘
//! ←→ Cutout/Card   Enter Import   Esc Cancel   type Name
//! ```

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::chrome::{self, Avatar, Canvas, Rect};
use crate::split_frame::{poll_key, Key};
use crate::term::{self, RawGuard};
use crate::ui;
use shomsky_avatar::store;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Cutout,
    Card,
}

impl Choice {
    fn mode(self) -> &'static str {
        match self {
            Choice::Cutout => "cutout",
            Choice::Card => "card",
        }
    }
}

/// `shomsky-avatar preview` output.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
struct Preview {
    cutout: PathBuf,
    card: PathBuf,
    confidence: String,
    reasons: Vec<String>,
    recommended: String,
    suggested_name: String,
}

struct ImportState {
    source: PathBuf,
    confidence: String,
    reasons: Vec<String>,
    recommended: Choice,
    cutout: Vec<String>,
    card: Vec<String>,
    choice: Choice,
    name: String,
    /// Validation / CLI error shown under the name.
    error: Option<String>,
    /// Second Enter after "already exists" replaces it.
    force: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Continue,
    Cancel,
    Import { mode: &'static str, name: String, force: bool },
}

impl ImportState {
    fn new(source: PathBuf, p: Preview, cutout: Vec<String>, card: Vec<String>) -> Self {
        let recommended = if p.recommended == "card" { Choice::Card } else { Choice::Cutout };
        Self {
            source,
            confidence: p.confidence,
            reasons: p.reasons,
            recommended,
            cutout,
            card,
            choice: recommended,
            name: p.suggested_name,
            error: None,
            force: false,
        }
    }
}

fn handle_key(s: &mut ImportState, key: Key) -> Action {
    match key {
        Key::Esc | Key::CtrlC => return Action::Cancel,
        Key::Left | Key::Right | Key::Tab => {
            s.choice = match s.choice {
                Choice::Cutout => Choice::Card,
                Choice::Card => Choice::Cutout,
            };
        }
        Key::Backspace => {
            s.name.pop();
            s.error = None;
            s.force = false;
        }
        Key::Char(c) if !c.is_control() => {
            if s.name.len() < store::MAX_NAME {
                s.name.push(c.to_ascii_lowercase());
            }
            s.error = None;
            s.force = false;
        }
        Key::Enter => match store::validate_name(&s.name) {
            Ok(()) => {
                return Action::Import {
                    mode: s.choice.mode(),
                    name: s.name.clone(),
                    force: s.force,
                }
            }
            Err(e) => s.error = Some(e),
        },
        _ => {}
    }
    Action::Continue
}

/// Pure frame for a `rows`×`cols` terminal.
fn render(s: &ImportState, rows: usize, cols: usize) -> Canvas {
    let cols = cols.clamp(40, term::MAX_COLS);
    let rows = rows.clamp(14, term::MAX_ROWS);
    let pal = chrome::palette();
    let (border, title_st, dim, text, accent) = (pal.border, pal.title, pal.dim, pal.text, pal.accent);
    let sel = pal.selection();

    let mut c = Canvas::new(cols, rows);
    let frame = Rect::new(0, 0, cols, rows - 2);
    let inner_w = cols - 2;
    let file = s
        .source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    c.frame(frame, &format!("import avatar ── {}", chrome::elide_end(&file, inner_w.saturating_sub(22))), "", border, title_st);

    // Guidance row.
    let conf_style = match s.confidence.as_str() {
        "high" => accent,
        "low" => pal.danger,
        _ => title_st,
    };
    let head = format!(" cutout confidence: {}", s.confidence);
    let hw = head.chars().count();
    c.fill_row(1, 1, hw, &head, conf_style);
    c.fill_row(1 + hw, 1, inner_w - hw, &format!(" · {}", s.reasons.join(" · ")), dim);

    // Two preview panels between rules.
    let top = 2;
    let bottom = frame.h - 4; // rule above the name row
    c.divider_h(top, 1, inner_w, border);
    c.divider_h(bottom, 1, inner_w, border);
    let left_w = (inner_w - 1) / 2;
    let right_w = inner_w - 1 - left_w;
    let div_x = 1 + left_w;
    c.divider_v(div_x, top + 1, bottom - top - 1, border);

    let panel_h = bottom - top - 2;
    for (choice, x, w, lines) in [
        (Choice::Cutout, 1, left_w, &s.cutout),
        (Choice::Card, div_x + 1, right_w, &s.card),
    ] {
        let picked = s.choice == choice;
        let rec = if s.recommended == choice { " (recommended)" } else { "" };
        let label = format!("{} {}{rec}", if picked { "▸" } else { " " }, choice.mode());
        c.fill_row(x, top + 1, w, &label, if picked { sel } else { title_st });
        let fitted = crate::brand_art::fit_lines(lines, w.saturating_sub(2), panel_h);
        c.put_art(Rect::new(x + 1, top + 2, w.saturating_sub(2), panel_h), &fitted, text);
    }

    // Name + status.
    c.fill_row(1, bottom + 1, inner_w, &format!(" name: {}▏", s.name), accent);
    let (msg, st) = match (&s.error, s.force) {
        (Some(e), true) => (format!(" {e} — Enter again to replace"), pal.danger),
        (Some(e), false) => (format!(" ! {e}"), pal.danger),
        (None, _) => (
            format!(
                " saves to {}/{}/ · shows in :menu → Theme",
                chrome::breadcrumb(&store::root().display().to_string(), 30),
                if s.name.is_empty() { "<name>" } else { &s.name }
            ),
            dim,
        ),
    };
    c.fill_row(1, bottom + 2, inner_w, &msg, st);

    let keys = [
        ("←→", "Cutout/Card"),
        ("Esc", "Cancel"),
        ("Enter", "Import"),
        ("type", "Name"),
    ];
    c.key_bar(0, rows - 2, cols, &keys, sel, dim);
    c
}

// ── Runtime ─────────────────────────────────────────────────────────────────

fn cli() -> String {
    std::env::var("SHOMSKY_AVATAR_BIN").unwrap_or_else(|_| "shomsky-avatar".into())
}

/// Run the CLI; `Ok(stdout)` or `Err(stderr)`.
fn run_cli(args: &[&str]) -> Result<String, String> {
    let out = Command::new(cli())
        .args(args)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cli()))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.trim().trim_start_matches("shomsky-avatar: ").to_string())
    }
}

/// Create a fresh, private temp directory with an unpredictable name.
/// `create_dir` (not `_all`) fails if the path already exists, so a planted
/// directory or symlink is never reused.
fn unique_temp_dir(prefix: &str) -> Result<PathBuf, String> {
    use std::hash::{BuildHasher, Hasher};
    let base = std::env::temp_dir();
    for _ in 0..16 {
        // RandomState is seeded from the OS per process; mix in time + pid.
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        h.write_u32(std::process::id());
        let dir = base.join(format!("{prefix}-{:016x}", h.finish()));
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
                }
                return Ok(dir);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("temp dir: {e}")),
        }
    }
    Err("temp dir: could not create a unique directory".into())
}

fn read_lines(p: &Path) -> Vec<String> {
    std::fs::read_to_string(p)
        .map(|t| t.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Raw + alt screen for the import flow.
struct TtyGuard {
    _raw: RawGuard,
}

impl TtyGuard {
    fn enter() -> Option<Self> {
        let raw = RawGuard::enter();
        if !raw.active() {
            return None;
        }
        let mut out = io::stdout().lock();
        let _ = write!(out, "\x1b[?1049h\x1b[?25l");
        let _ = out.flush();
        Some(Self { _raw: raw })
    }
}

impl Drop for TtyGuard {
    fn drop(&mut self) {
        let mut out = io::stdout().lock();
        let _ = write!(out, "\x1b[?1049l\x1b[?25h\x1b[0m");
        let _ = out.flush();
    }
}

fn interactive() -> bool {
    io::stdout().is_terminal() && ui::color_enabled()
}

/// Paint a one-line notice while the CLI works (conversion takes ~0.5s).
fn busy_frame(msg: &str) {
    let (rows, cols) = term::term_size();
    let pal = chrome::palette();
    let mut c = Canvas::new(cols.max(40), rows.max(8));
    let r = Rect::new(0, 0, c.cols, c.rows);
    c.frame(r, "import avatar", "", pal.border, pal.title);
    c.put_art(r.inner(), &[msg.to_string()], pal.dim);
    c.flush();
}

/// Full interactive import. Returns the new avatar's name on success.
pub fn run_import(cwd: &Path, path: Option<PathBuf>) -> Result<Option<String>, String> {
    if !interactive() {
        return Err("interactive import needs a colour TTY — use: shomsky-avatar import <image> --name NAME".into());
    }
    let _guard = TtyGuard::enter().ok_or("could not enter raw mode")?;
    let Some(src) = path.or_else(|| crate::edit_picker::pick_image_in_place(cwd.to_path_buf())) else {
        return Ok(None);
    };
    let src = if src.is_absolute() { src } else { cwd.join(src) };
    busy_frame(&format!("converting {} …", src.display()));
    let tmp = unique_temp_dir("shomsky-avatar-preview")?;
    let json = run_cli(&["preview", &src.to_string_lossy(), "--out", &tmp.to_string_lossy()]);
    let json = match json {
        Ok(j) => j,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };
    let preview: Preview = serde_json::from_str(&json).map_err(|e| format!("bad preview output: {e}"))?;
    let mut state = ImportState::new(
        src.clone(),
        preview.clone(),
        read_lines(&preview.cutout),
        read_lines(&preview.card),
    );
    let _ = std::fs::remove_dir_all(&tmp);

    loop {
        let (rows, cols) = term::term_size();
        render(&state, rows, cols).flush();
        let Some(key) = poll_key(Duration::from_millis(50)) else {
            continue;
        };
        match handle_key(&mut state, key) {
            Action::Continue => {}
            Action::Cancel => return Ok(None),
            Action::Import { mode, name, force } => {
                let src_s = src.to_string_lossy();
                let mut args = vec!["import", &src_s, "--name", &name, "--mode", mode];
                if force {
                    args.push("--force");
                }
                match run_cli(&args) {
                    Ok(_) => {
                        activate(&name);
                        return Ok(Some(name));
                    }
                    Err(e) => {
                        state.force = e.contains("already exists");
                        state.error = Some(e.lines().next().unwrap_or("import failed").to_string());
                    }
                }
            }
        }
    }
}

/// Reload imports and make `name` the active, persisted avatar.
fn activate(name: &str) {
    chrome::reload_custom_avatars();
    if let Some(a) = Avatar::parse(name) {
        let _ = chrome::save_avatar(a);
    }
}

/// `:avatar …` dispatcher. Prints results to the shell.
pub fn meta(cwd: &Path, args: &str) {
    let mut it = args.split_whitespace();
    let sub = it.next().unwrap_or("list");
    let rest: Vec<&str> = it.collect();
    let resolve = |p: &str| {
        let p = PathBuf::from(p);
        if p.is_absolute() {
            p
        } else {
            cwd.join(p)
        }
    };
    match sub {
        "list" | "ls" => {
            chrome::reload_custom_avatars();
            let active = chrome::active_avatar();
            for a in chrome::avatar_choices() {
                let mark = if a == active { "●" } else { " " };
                println!(" {mark} {:<16} {}", a.name(), a.detail());
            }
        }
        "import" => match run_import(cwd, rest.first().map(|p| resolve(p))) {
            Ok(Some(name)) => println!("avatar: imported '{name}' and made it active (:menu → Theme to switch)"),
            Ok(None) => println!("avatar: import cancelled"),
            Err(e) => eprintln!("avatar: {e}"),
        },
        "use" => match rest.first().and_then(|n| {
            chrome::reload_custom_avatars();
            Avatar::parse(n)
        }) {
            Some(a) => {
                let _ = chrome::save_avatar(a);
                println!("avatar: now using '{}'", a.name());
            }
            None => eprintln!("avatar: unknown avatar — try :avatar list"),
        },
        "busy" => {
            let Some(name) = rest.first() else {
                eprintln!("usage: :avatar busy <name> [image]");
                return;
            };
            let img = match rest.get(1) {
                Some(p) => Some(resolve(p)),
                None if interactive() => {
                    let _g = TtyGuard::enter();
                    crate::edit_picker::pick_image_in_place(cwd.to_path_buf())
                }
                None => None,
            };
            let Some(img) = img else {
                println!("avatar: cancelled");
                return;
            };
            match run_cli(&["busy", name, &img.to_string_lossy()]) {
                Ok(msg) => {
                    chrome::reload_custom_avatars();
                    println!("avatar: {msg}");
                }
                Err(e) => eprintln!("avatar: {e}"),
            }
        }
        "rm" | "remove" => {
            let Some(name) = rest.first() else {
                eprintln!("usage: :avatar rm <name>");
                return;
            };
            let was_active = chrome::active_avatar().name() == *name;
            match store::remove(&store::root(), name) {
                Ok(()) => {
                    chrome::reload_custom_avatars();
                    if was_active {
                        let _ = chrome::save_avatar(Avatar::Navi);
                    }
                    println!("avatar: removed '{name}'");
                }
                Err(e) => eprintln!("avatar: {e}"),
            }
        }
        _ => eprintln!("usage: :avatar [list | import [image] | use <name> | busy <name> [image] | rm <name>]"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::Theme;
    use crate::tui_snap::{assert_snapshot, pin};

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    fn fixture(confidence: &str, recommended: &str) -> ImportState {
        ImportState::new(
            PathBuf::from("/engram/user/pictures/mana.jpg"),
            Preview {
                cutout: PathBuf::new(),
                card: PathBuf::new(),
                confidence: confidence.into(),
                reasons: vec!["clean backdrop, single subject".into()],
                recommended: recommended.into(),
                suggested_name: "my-mana".into(),
            },
            // Shipped art stands in for CLI output (same format).
            lines(include_str!("../assets/brand/mana-rest.txt")),
            lines(include_str!("../assets/brand/leaf-rest.txt")),
        )
    }

    #[test]
    fn snapshot_import_screen() {
        let _pin = pin(Theme::Harbor, Avatar::Navi);
        let s = fixture("high", "cutout");
        assert_snapshot("avatar_import_80x24", &render(&s, 24, 80));
        assert_snapshot("avatar_import_120x40", &render(&s, 40, 120));
        let mut s = fixture("low", "card");
        s.reasons = vec!["subject touches the frame edge".into(), "4 separate pieces".into()];
        s.error = Some("'my-mana' already exists (use --force to replace)".into());
        s.force = true;
        assert_snapshot("avatar_import_low_card_80x24", &render(&s, 24, 80));
    }

    #[test]
    fn keys_choose_mode_edit_name_and_import() {
        let mut s = fixture("high", "cutout");
        assert_eq!(s.choice, Choice::Cutout);
        handle_key(&mut s, Key::Right);
        assert_eq!(s.choice, Choice::Card);
        for _ in 0.."my-mana".len() {
            handle_key(&mut s, Key::Backspace);
        }
        handle_key(&mut s, Key::Enter);
        assert!(s.error.is_some(), "empty name rejected");
        for c in "Kitty".chars() {
            handle_key(&mut s, Key::Char(c));
        }
        assert_eq!(
            handle_key(&mut s, Key::Enter),
            Action::Import { mode: "card", name: "kitty".into(), force: false }
        );
        assert_eq!(handle_key(&mut s, Key::Esc), Action::Cancel);
    }

    #[test]
    fn low_confidence_recommends_card() {
        let s = fixture("low", "card");
        assert_eq!(s.choice, Choice::Card);
    }

    #[test]
    fn temp_dirs_are_unique_private_and_fresh() {
        let a = unique_temp_dir("shomsky-test").unwrap();
        let b = unique_temp_dir("shomsky-test").unwrap();
        assert_ne!(a, b);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&a).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn preview_json_parses() {
        let j = r#"{"cutout":"/t/cutout.txt","card":"/t/card.txt","confidence":"medium","reasons":["x"],"coverage":0.3,"recommended":"cutout","score":{"iou":1.0,"de":0.0,"ssim":1.0},"suggested_name":"cat"}"#;
        let p: Preview = serde_json::from_str(j).unwrap();
        assert_eq!(p.suggested_name, "cat");
        assert_eq!(p.confidence, "medium");
    }
}
