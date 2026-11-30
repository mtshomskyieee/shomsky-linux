//! Full-screen file picker for bare `:edit` (and `^O` inside the editor).
//!
//! The layout follows pico's discoverable two-row shortcut bar and
//! Midnight Commander's information-dense panel, so the frame carries
//! information rather than decoration:
//!
//! ```text
//! ┌ edit ── …/projects/shomsky ──────────────┬────────┬─────────────┐
//! │ Name                                     │   Size │ Modified    │
//! │ ..                                       │ UP-DIR │             ▲
//! │ src/                                     │    DIR │ 11-29 14:02 █
//! │ Cargo.toml                               │   1.2K │ 11-30 09:12 ▼
//! ├──────────────────────────────────────────┴────────┴─────────────┤
//! │ Cargo.toml   1,204 B   rw-r--r--                      4/6   66% │
//! ├ Recent ^R ──────────────────────────────────────────────────────┤
//! │ 1 notes.md   2 repl.rs   3 sine.md                              │
//! └ type to filter ─────────────────────────────────────────────────┘
//! ^G Help    ^N New file  ^R Recent    ← Parent    Esc Quit
//! ^C Cancel  ^T Show dots Tab Panels   → Open dir  PgDn Page
//! ```
//!
//! `render(state, rows, cols)` is pure and `handle_key` is the only state
//! transition, so the whole picker is snapshot-tested (ADR-0017).

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::chrome::{self, Canvas, Rect};
use crate::quickyn_tui::{BrowserEntry, FileBrowser};
use crate::split_frame::{poll_key, Key};
use crate::term::{self, RawGuard};
use crate::ui;

/// Recent files shown in the strip (number keys 1–9 open them).
const RECENT_MAX: usize = 9;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mode {
    Browse,
    NewName { buf: String, error: Option<String> },
    Help,
}

/// What the picker is choosing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Any file to edit (or a new one).
    Edit,
    /// An existing PNG/JPEG for `:avatar import` (directories + images only).
    Image,
}

const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Files,
    Recent,
}

struct PickerState {
    kind: Kind,
    browser: FileBrowser,
    mode: Mode,
    focus: Focus,
    /// Recently edited files, newest first.
    recent: Vec<PathBuf>,
    recent_sel: usize,
    /// First visible list row.
    offset: usize,
    /// Visible list rows (from the last layout; drives PgUp/PgDn).
    page: usize,
}

/// What the event loop should do after a key.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Continue,
    Cancel,
    Open(PathBuf),
}

impl PickerState {
    fn new(cwd: PathBuf, recent: Vec<PathBuf>) -> Self {
        Self::with_kind(Kind::Edit, cwd, recent)
    }

    fn with_kind(kind: Kind, cwd: PathBuf, recent: Vec<PathBuf>) -> Self {
        let mut s = Self {
            kind,
            browser: FileBrowser::open(cwd),
            mode: Mode::Browse,
            focus: Focus::Files,
            recent,
            recent_sel: 0,
            offset: 0,
            page: 10,
        };
        s.apply_kind_filter();
        s.select_first_real();
        s
    }

    fn reload(&mut self) {
        self.browser.reload();
        self.apply_kind_filter();
    }

    /// Image mode lists directories and images only.
    fn apply_kind_filter(&mut self) {
        if self.kind == Kind::Image {
            self.browser.entries.retain(|e| {
                e.is_dir
                    || Path::new(&e.name)
                        .extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| IMAGE_EXTS.contains(&x.to_ascii_lowercase().as_str()))
            });
        }
    }

    fn len(&self) -> usize {
        self.browser.entries.len()
    }

    fn selected(&self) -> Option<&BrowserEntry> {
        self.browser.entries.get(self.browser.selected)
    }

    /// Land on the first entry after `..` (what you usually want).
    fn select_first_real(&mut self) {
        self.browser.selected = if self.len() > 1 { 1 } else { 0 };
        self.offset = 0;
    }

    fn select(&mut self, idx: usize) {
        let n = self.len();
        self.browser.selected = if n == 0 { 0 } else { idx.min(n - 1) };
        self.ensure_visible();
    }

    fn select_name(&mut self, name: &str) {
        match self.browser.entries.iter().position(|e| e.name == name) {
            Some(i) => self.select(i),
            None => self.select_first_real(),
        }
    }

    fn ensure_visible(&mut self) {
        let page = self.page.max(1);
        let sel = self.browser.selected;
        if sel < self.offset {
            self.offset = sel;
        } else if sel >= self.offset + page {
            self.offset = sel + 1 - page;
        }
        self.offset = self.offset.min(self.len().saturating_sub(page));
    }

    fn go_parent(&mut self) {
        let child = self
            .browser
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        if let Some(parent) = self.browser.dir.parent().map(Path::to_path_buf) {
            self.browser.dir = parent;
            self.browser.filter.clear();
            self.reload();
            match child {
                Some(name) => self.select_name(&name),
                None => self.select_first_real(),
            }
        }
    }

    fn enter_dir(&mut self, name: &str) {
        if name == ".." {
            self.go_parent();
            return;
        }
        self.browser.dir = self.browser.dir.join(name);
        self.browser.filter.clear();
        self.reload();
        self.select_first_real();
    }

    fn toggle_hidden(&mut self) {
        let keep = self.selected().map(|e| e.name.clone());
        self.browser.show_hidden = !self.browser.show_hidden;
        self.reload();
        match keep {
            Some(name) => self.select_name(&name),
            None => self.select_first_real(),
        }
    }

    fn refilter(&mut self) {
        self.reload();
        // Jump to the first match rather than `..`.
        self.select_first_real();
    }
}

/// `None` → valid; `Some(reason)` otherwise.
fn validate_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("name is empty")
    } else if name.contains('/') {
        Some("no '/' — pick the directory first")
    } else if name == "." || name == ".." {
        Some("reserved name")
    } else {
        None
    }
}

/// Pure key → state transition (directory listing is the only IO).
fn handle_key(state: &mut PickerState, key: Key) -> Action {
    match &mut state.mode {
        Mode::Help => {
            state.mode = Mode::Browse;
            return Action::Continue;
        }
        Mode::NewName { buf, error } => {
            match key {
                Key::Esc | Key::CtrlC => state.mode = Mode::Browse,
                Key::Enter => {
                    let name = buf.trim().to_string();
                    match validate_name(&name) {
                        None => return Action::Open(state.browser.dir.join(name)),
                        Some(why) => *error = Some(why.into()),
                    }
                }
                Key::Backspace => {
                    buf.pop();
                    *error = None;
                }
                Key::Char(c) if !c.is_control() && buf.len() < 200 => {
                    buf.push(c);
                    *error = None;
                }
                _ => {}
            }
            return Action::Continue;
        }
        Mode::Browse => {}
    }

    // Global keys in browse mode.
    match key {
        Key::CtrlC | Key::F(10) => return Action::Cancel,
        Key::CtrlG | Key::F(1) => {
            state.mode = Mode::Help;
            return Action::Continue;
        }
        Key::CtrlN if state.kind == Kind::Edit => {
            state.mode = Mode::NewName {
                buf: String::new(),
                error: None,
            };
            return Action::Continue;
        }
        Key::CtrlT => {
            state.toggle_hidden();
            return Action::Continue;
        }
        Key::CtrlR if !state.recent.is_empty() => {
            state.focus = Focus::Recent;
            return Action::Continue;
        }
        Key::Tab if !state.recent.is_empty() => {
            state.focus = match state.focus {
                Focus::Files => Focus::Recent,
                Focus::Recent => Focus::Files,
            };
            return Action::Continue;
        }
        _ => {}
    }

    match state.focus {
        Focus::Recent => {
            let n = state.recent.len();
            match key {
                Key::Esc => state.focus = Focus::Files,
                Key::Left | Key::Up => state.recent_sel = state.recent_sel.saturating_sub(1),
                Key::Right | Key::Down => {
                    state.recent_sel = (state.recent_sel + 1).min(n.saturating_sub(1))
                }
                Key::Enter => {
                    if let Some(p) = state.recent.get(state.recent_sel) {
                        return Action::Open(p.clone());
                    }
                }
                Key::Char(c @ '1'..='9') => {
                    let i = c as usize - '1' as usize;
                    if let Some(p) = state.recent.get(i) {
                        return Action::Open(p.clone());
                    }
                }
                _ => {}
            }
        }
        Focus::Files => match key {
            Key::Esc => {
                if state.browser.filter.is_empty() {
                    return Action::Cancel;
                }
                state.browser.filter.clear();
                state.refilter();
            }
            Key::Up => state.select(state.browser.selected.saturating_sub(1)),
            Key::Down => state.select(state.browser.selected + 1),
            Key::PageUp => state.select(state.browser.selected.saturating_sub(state.page.max(1))),
            Key::PageDown => state.select(state.browser.selected + state.page.max(1)),
            Key::Home => state.select(0),
            Key::End => state.select(state.len().saturating_sub(1)),
            Key::Left => state.go_parent(),
            Key::Right | Key::Enter => {
                if let Some(e) = state.selected().cloned() {
                    if e.is_dir {
                        state.enter_dir(&e.name);
                    } else if key == Key::Enter {
                        return Action::Open(state.browser.dir.join(&e.name));
                    }
                }
            }
            Key::Backspace => {
                if state.browser.filter.is_empty() {
                    state.go_parent();
                } else {
                    state.browser.filter.pop();
                    state.refilter();
                }
            }
            Key::Char(c) if !c.is_control() => {
                state.browser.filter.push(c);
                state.refilter();
            }
            _ => {}
        },
    }
    Action::Continue
}

// ── Layout ──────────────────────────────────────────────────────────────────

const SIZE_W: usize = 7;
const MOD_W: usize = 11;

struct Layout {
    cols: usize,
    rows: usize,
    /// Frame (everything above the key bar).
    frame: Rect,
    header_y: usize,
    list_y: usize,
    list_h: usize,
    status_y: usize,
    /// Recent strip row (its rule sits just above).
    recent_y: Option<usize>,
    name_w: usize,
    show_size: bool,
    show_mod: bool,
}

fn layout(rows: usize, cols: usize, has_recent: bool) -> Layout {
    let cols = cols.clamp(40, term::MAX_COLS);
    let rows = rows.clamp(12, term::MAX_ROWS);
    let frame = Rect::new(0, 0, cols, rows - 2);
    let inner_w = cols - 2;
    // Degrade gracefully: Modified, then Size, then the Recent strip.
    let show_mod = inner_w >= 56;
    let show_size = inner_w >= 36;
    let recent_rows = if has_recent && rows >= 16 { 2 } else { 0 };
    let header_y = 1;
    let list_y = 2;
    // top border, header, list…, rule, status, [rule, recent], bottom border
    let list_h = (frame.h - 2 - 1 - 2 - recent_rows).max(1);
    let status_y = list_y + list_h + 1;
    let recent_y = (recent_rows > 0).then_some(status_y + 2);
    let name_w = inner_w
        - if show_size { SIZE_W + 3 } else { 0 }
        - if show_mod { MOD_W + 3 } else { 0 };
    Layout {
        cols,
        rows,
        frame,
        header_y,
        list_y,
        list_h,
        status_y,
        recent_y,
        name_w,
        show_size,
        show_mod,
    }
}

// ── Formatting ──────────────────────────────────────────────────────────────

fn human_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["", "K", "M", "G", "T"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n}")
    } else if v < 10.0 {
        format!("{v:.1}{}", UNITS[u])
    } else {
        format!("{v:.0}{}", UNITS[u])
    }
}

fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `MM-DD HH:MM` in UTC (the container's clock; no tz database needed).
fn fmt_mtime(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{m:02}-{d:02} {:02}:{:02}", rem / 3600, (rem % 3600) / 60)
}

fn perms(mode: u32) -> String {
    let bit = |b: u32, c: char| if mode & b != 0 { c } else { '-' };
    [
        bit(0o400, 'r'),
        bit(0o200, 'w'),
        bit(0o100, 'x'),
        bit(0o040, 'r'),
        bit(0o020, 'w'),
        bit(0o010, 'x'),
        bit(0o004, 'r'),
        bit(0o002, 'w'),
        bit(0o001, 'x'),
    ]
    .iter()
    .collect()
}

fn display_name(e: &BrowserEntry) -> String {
    let link = e.meta.is_some_and(|m| m.symlink);
    match (e.name.as_str(), e.is_dir, link) {
        ("..", _, _) => "..".into(),
        (n, true, true) => format!("{n}/@"),
        (n, true, false) => format!("{n}/"),
        (n, false, true) => format!("{n}@"),
        (n, false, false) => n.into(),
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

// ── Render ──────────────────────────────────────────────────────────────────

/// Pure frame for a `rows`×`cols` terminal.
fn render(state: &PickerState, rows: usize, cols: usize) -> Canvas {
    let lay = layout(rows, cols, !state.recent.is_empty());
    let pal = chrome::palette();
    let (border, title_st, dim, text, accent) = (pal.border, pal.title, pal.dim, pal.text, pal.accent);
    let sel = pal.selection();
    let files_focused = state.focus == Focus::Files && state.mode == Mode::Browse;

    let mut canvas = Canvas::new(lay.cols, lay.rows);
    let inner_w = lay.cols - 2;
    let dir = state.browser.dir.display().to_string();
    let hidden = if state.browser.show_hidden { " · dotfiles" } else { "" };
    let what = match state.kind {
        Kind::Edit => "edit",
        Kind::Image => "import avatar · png/jpg",
    };
    let title = format!(
        "{what} ── {}{hidden}",
        chrome::breadcrumb(&dir, inner_w.saturating_sub(8 + what.len() + hidden.len()))
    );
    let footer = if state.browser.filter.is_empty() {
        "type to filter".to_string()
    } else {
        format!("Filter: {}▏", state.browser.filter)
    };
    canvas.frame(lay.frame, &title, &footer, border, title_st);

    // Column rules: header + list, joined to the top border and status rule.
    let list_end = lay.list_y + lay.list_h;
    canvas.divider_h(list_end, 1, inner_w, border);
    let size_x = 1 + lay.name_w + 1;
    let mod_x = size_x + if lay.show_size { SIZE_W + 3 } else { 0 };
    if lay.show_size {
        canvas.divider_v(size_x - 1, lay.header_y, lay.list_h + 1, border);
    }
    if lay.show_mod {
        canvas.divider_v(mod_x - 1, lay.header_y, lay.list_h + 1, border);
    }

    // Header row.
    canvas.fill_row(1, lay.header_y, lay.name_w, " Name", title_st);
    if lay.show_size {
        canvas.fill_row(size_x, lay.header_y, SIZE_W + 2, &format!(" {:>w$} ", "Size", w = SIZE_W), title_st);
    }
    if lay.show_mod {
        canvas.fill_row(mod_x, lay.header_y, MOD_W + 2, " Modified", title_st);
    }

    // Listing.
    let filter_l = state.browser.filter.to_ascii_lowercase();
    let total = state.len();
    let offset = state.offset.min(total.saturating_sub(lay.list_h));
    for row in 0..lay.list_h {
        let idx = offset + row;
        let y = lay.list_y + row;
        let Some(e) = state.browser.entries.get(idx) else {
            break;
        };
        let is_sel = idx == state.browser.selected;
        let base = if is_sel && files_focused {
            sel
        } else if e.is_dir {
            title_st
        } else {
            text
        };
        let name = chrome::elide_end(&format!(" {}", display_name(e)), lay.name_w);
        canvas.fill_row(1, y, lay.name_w, &name, base);
        // Highlight the filter match (not on the selection bar).
        if !filter_l.is_empty() && !(is_sel && files_focused) {
            if let Some(at) = e.name.to_ascii_lowercase().find(&filter_l) {
                let start = 1 + 1 + e.name[..at].chars().count();
                let len = filter_l.chars().count();
                if start + len <= 1 + lay.name_w {
                    let hit: String = e.name[at..].chars().take(len).collect();
                    canvas.fill_row(start, y, len, &hit, accent);
                }
            }
        }
        if lay.show_size {
            let size = match (&e.meta, e.name.as_str(), e.is_dir) {
                (_, "..", _) => "UP-DIR".to_string(),
                (_, _, true) => "DIR".to_string(),
                (Some(m), _, false) => human_size(m.size),
                (None, _, false) => String::new(),
            };
            canvas.fill_row(size_x, y, SIZE_W + 2, &format!(" {size:>w$} ", w = SIZE_W), base);
        }
        if lay.show_mod {
            let m = e
                .meta
                .filter(|_| e.name != "..")
                .map(|m| fmt_mtime(m.mtime))
                .unwrap_or_default();
            canvas.fill_row(mod_x, y, MOD_W + 2, &format!(" {m} "), base);
        }
        if is_sel && files_focused {
            // Paint the bar through the column gaps too (dividers stay).
            for x in 1..=inner_w {
                if canvas.glyph_at(x, y) == Some(' ') {
                    canvas.put(x, y, ' ', sel);
                }
            }
        }
    }
    canvas.scrollbar(lay.cols - 1, lay.list_y, lay.list_h, offset, lay.list_h, total, border);

    // MC mini-status: what the cursor is on + where you are.
    let (left, center) = match state.selected() {
        Some(e) if e.name == ".." => (" .. parent directory".to_string(), String::new()),
        Some(e) => {
            let meta = e.meta.map(|m| {
                let size = if e.is_dir {
                    "dir".to_string()
                } else {
                    format!("{} B", grouped(m.size))
                };
                format!("{size}   {}", perms(m.mode))
            });
            (format!(" {}", display_name(e)), meta.unwrap_or_default())
        }
        None => (" (empty)".to_string(), String::new()),
    };
    let pos = if total == 0 {
        "0/0 ".to_string()
    } else {
        let pct = (state.browser.selected + 1) * 100 / total;
        format!("{}/{total}  {pct:>3}% ", state.browser.selected + 1)
    };
    canvas.status_line(1, lay.status_y, inner_w, &left, &center, &pos, dim);

    // Recent strip.
    if let Some(ry) = lay.recent_y {
        canvas.divider_h(ry - 1, 1, inner_w, border);
        let label = if state.focus == Focus::Recent { " Recent ▸ " } else { " Recent ^R " };
        canvas.fill_row(2, ry - 1, label.chars().count(), label, title_st);
        let mut x = 1;
        for (i, p) in state.recent.iter().take(RECENT_MAX).enumerate() {
            let item = format!(" {} {} ", i + 1, file_name(p));
            let w = item.chars().count();
            if x + w > 1 + inner_w {
                break;
            }
            let st = if state.focus == Focus::Recent && i == state.recent_sel {
                sel
            } else {
                text
            };
            canvas.fill_row(x, ry, w, &item, st);
            x += w + 1;
        }
    }

    // pico key bar under the frame.
    let esc = if state.browser.filter.is_empty() { "Quit" } else { "Clear filter" };
    let dots = if state.browser.show_hidden { "Hide dots" } else { "Show dots" };
    let new_key = match state.kind {
        Kind::Edit => ("^N", "New file"),
        Kind::Image => ("Enter", "Choose"),
    };
    let keys: Vec<(&str, &str)> = vec![
        ("^G", "Help"),
        ("^C", "Cancel"),
        new_key,
        ("^T", dots),
        ("^R", "Recent"),
        ("Tab", "Panels"),
        ("←", "Parent"),
        ("→", "Open dir"),
        ("Esc", esc),
        ("PgDn", "Page"),
    ];
    // Recent/Tab do nothing without history (e.g. image mode) — don't advertise them.
    let keys: Vec<(&str, &str)> = if state.recent.is_empty() {
        keys.into_iter().filter(|(k, _)| *k != "^R" && *k != "Tab").collect()
    } else {
        keys
    };
    let key_st = sel;
    canvas.key_bar(0, lay.rows - 2, lay.cols, &keys, key_st, dim);

    match &state.mode {
        Mode::Browse => {}
        Mode::Help => {
            let lines = [
                "↑↓ PgUp PgDn Home End   move",
                "Enter                   open file / enter dir",
                "→  ←  (Backspace)       enter dir / parent",
                "type                    filter this directory",
                "Esc                     clear filter, then quit",
                "^N                      create a new file here",
                "^T                      show / hide dotfiles",
                "^R  Tab                 recent files (1–9 open)",
                "^C  F10                 cancel",
                "",
                "any key closes this help",
            ];
            canvas.overlay(lay.frame, 54, lines.len() + 2, "help", &lines, pal.overlay_border, title_st, text);
        }
        Mode::NewName { buf, error } => {
            let crumb = chrome::breadcrumb(&dir, 36);
            let prompt = format!("> {buf}▏");
            let err = error.as_deref().map(|e| format!("! {e}")).unwrap_or_default();
            let lines = [
                format!("in {crumb}"),
                prompt,
                err,
                "Enter create · Esc cancel".to_string(),
            ];
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            canvas.overlay(lay.frame, 46, 6, "new file", &refs, pal.overlay_border, title_st, text);
        }
    }
    canvas
}

// ── Runtime ─────────────────────────────────────────────────────────────────

/// Raw + alt screen; always leaves the alt buffer on Drop.
struct PickerTtyGuard {
    _raw: RawGuard,
}

impl PickerTtyGuard {
    fn enter() -> Option<Self> {
        let raw = RawGuard::enter();
        if !raw.active() {
            return None;
        }
        {
            let mut out = io::stdout().lock();
            let _ = write!(out, "\x1b[?1049h\x1b[?25l");
            let _ = out.flush();
        }
        Some(Self { _raw: raw })
    }
}

impl Drop for PickerTtyGuard {
    fn drop(&mut self) {
        let mut out = io::stdout().lock();
        let _ = write!(out, "\x1b[?1049l\x1b[?25h\x1b[0m");
        let _ = out.flush();
    }
}

fn load_recent() -> Vec<PathBuf> {
    crate::edit_history::load(&crate::edit_history::history_path())
        .into_iter()
        .map(|v| PathBuf::from(v.path))
        .filter(|p| p.is_file())
        .take(RECENT_MAX)
        .collect()
}

/// Returns a chosen path, or `None` if the user cancelled.
pub fn run(cwd: PathBuf) -> Option<PathBuf> {
    if !(io::stdout().is_terminal() && ui::color_enabled()) {
        println!("edit: interactive picker only — use :edit <path>");
        return None;
    }
    let Some(_guard) = PickerTtyGuard::enter() else {
        println!("edit: could not enter raw mode — try :edit from a real TTY");
        return None;
    };
    run_in_place(cwd)
}

/// Picker loop for callers that already own raw mode + the alt screen
/// (the editor's `^O`).
pub fn run_in_place(cwd: PathBuf) -> Option<PathBuf> {
    picker_loop(PickerState::new(cwd, load_recent()))
}

/// Choose a PNG/JPEG (for `:avatar import`). Caller owns raw mode + alt screen.
pub fn pick_image_in_place(cwd: PathBuf) -> Option<PathBuf> {
    picker_loop(PickerState::with_kind(Kind::Image, cwd, Vec::new()))
}

fn picker_loop(mut state: PickerState) -> Option<PathBuf> {
    loop {
        let (rows, cols) = term::term_size();
        state.page = layout(rows, cols, !state.recent.is_empty()).list_h;
        state.ensure_visible();
        render(&state, rows, cols).flush();
        let Some(key) = poll_key(Duration::from_millis(50)) else {
            continue;
        };
        match handle_key(&mut state, key) {
            Action::Continue => {}
            Action::Cancel => return None,
            Action::Open(path) => return Some(path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::{Avatar, Theme};
    use crate::quickyn_tui::EntryMeta;
    use crate::tui_snap::{assert_snapshot, pin};

    /// 2026-11-30 09:12 UTC.
    const T0: i64 = 1_796_029_920;

    fn entry(name: &str, is_dir: bool, size: u64, age_min: i64, mode: u32) -> BrowserEntry {
        BrowserEntry {
            name: name.into(),
            is_dir,
            meta: (name != "..").then_some(EntryMeta {
                size,
                mtime: T0 - age_min * 60,
                mode,
                symlink: false,
            }),
        }
    }

    /// Deterministic listing — no disk, so snapshots are stable.
    fn fixture(hidden: bool) -> PickerState {
        let mut entries = vec![entry("..", true, 0, 0, 0)];
        if hidden {
            entries.push(entry(".git", true, 4096, 5, 0o755));
        }
        entries.extend([
            entry("assets", true, 4096, 60 * 30, 0o755),
            entry("docs", true, 4096, 60 * 4, 0o755),
            entry("src", true, 4096, 19 * 60, 0o755),
        ]);
        if hidden {
            entries.push(entry(".gitignore", false, 412, 60 * 24 * 3, 0o644));
        }
        entries.extend([
            entry("Cargo.lock", false, 71_833, 60 * 26, 0o644),
            entry("Cargo.toml", false, 1_204, 0, 0o644),
            entry("README.md", false, 9_417, 60 * 50, 0o644),
            entry("build.sh", false, 2_310, 60 * 24 * 12, 0o755),
            entry("notes.md", false, 88, 3, 0o600),
        ]);
        let mut s = PickerState {
            kind: Kind::Edit,
            browser: FileBrowser {
                dir: PathBuf::from("/engram/user/projects/shomsky"),
                entries,
                filter: String::new(),
                selected: 0,
                show_hidden: hidden,
            },
            mode: Mode::Browse,
            focus: Focus::Files,
            recent: vec![
                PathBuf::from("/engram/user/notes.md"),
                PathBuf::from("/engram/user/projects/shomsky/src/repl.rs"),
                PathBuf::from("/engram/user/projects/shomsky/docs/sine.md"),
            ],
            recent_sel: 0,
            offset: 0,
            page: 10,
        };
        s.select_name("Cargo.toml");
        s
    }

    fn snap(name: &str, s: &mut PickerState, rows: usize, cols: usize) {
        s.page = layout(rows, cols, !s.recent.is_empty()).list_h;
        s.ensure_visible();
        assert_snapshot(name, &render(s, rows, cols));
    }

    #[test]
    fn snapshot_picker_states() {
        let _pin = pin(Theme::Harbor, Avatar::Navi);
        let mut s = fixture(false);
        snap("picker_browse_80x24", &mut s, 24, 80);
        snap("picker_browse_120x40", &mut s, 40, 120);
        snap("picker_narrow_60x20", &mut s, 20, 60);
        snap("picker_tiny_40x12", &mut s, 12, 40);

        let mut s = fixture(true);
        snap("picker_dotfiles_80x24", &mut s, 24, 80);

        let mut s = fixture(false);
        s.browser.filter = "car".into();
        s.browser.entries.retain(|e| e.name == ".." || e.name.to_lowercase().contains("car"));
        s.select_name("Cargo.toml");
        snap("picker_filtered_80x24", &mut s, 24, 80);

        let mut s = fixture(false);
        s.focus = Focus::Recent;
        s.recent_sel = 1;
        snap("picker_recent_80x24", &mut s, 24, 80);

        let mut s = fixture(false);
        s.mode = Mode::Help;
        snap("picker_help_80x24", &mut s, 24, 80);

        let mut s = fixture(false);
        s.mode = Mode::NewName {
            buf: "todo/.md".into(),
            error: Some("no '/' — pick the directory first".into()),
        };
        snap("picker_new_name_80x24", &mut s, 24, 80);
    }

    #[test]
    fn scrolls_long_listings_with_page_keys() {
        let mut s = fixture(false);
        s.browser.entries.extend((0..60).map(|i| entry(&format!("f{i:02}.txt"), false, i, i as i64, 0o644)));
        s.page = 10;
        s.select(0);
        handle_key(&mut s, Key::PageDown);
        assert_eq!(s.browser.selected, 10);
        assert_eq!(s.offset, 1);
        handle_key(&mut s, Key::End);
        assert_eq!(s.browser.selected, s.len() - 1);
        assert_eq!(s.offset, s.len() - 10);
        handle_key(&mut s, Key::PageDown); // clamps
        assert_eq!(s.browser.selected, s.len() - 1);
        handle_key(&mut s, Key::Home);
        assert_eq!((s.browser.selected, s.offset), (0, 0));
        let _pin = pin(Theme::Harbor, Avatar::Navi);
        s.select(35);
        snap("picker_scrolled_80x24", &mut s, 24, 80);
    }

    #[test]
    fn esc_clears_filter_before_quitting() {
        let dir = std::env::temp_dir().join(format!("edit-pick-esc-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("alpha.txt"), "a").unwrap();
        std::fs::write(dir.join("beta.txt"), "b").unwrap();
        let mut s = PickerState::new(dir.clone(), vec![]);
        handle_key(&mut s, Key::Char('b'));
        assert_eq!(s.selected().unwrap().name, "beta.txt");
        assert_eq!(handle_key(&mut s, Key::Esc), Action::Continue);
        assert!(s.browser.filter.is_empty());
        assert_eq!(s.len(), 3);
        assert_eq!(handle_key(&mut s, Key::Esc), Action::Cancel);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn left_goes_up_and_reselects_the_dir_we_left() {
        let root = std::env::temp_dir().join(format!("edit-pick-nav-{}", std::process::id()));
        let _ = std::fs::create_dir_all(root.join("aaa"));
        let _ = std::fs::create_dir_all(root.join("zzz"));
        let mut s = PickerState::new(root.join("zzz"), vec![]);
        handle_key(&mut s, Key::Left);
        assert_eq!(s.browser.dir, root);
        assert_eq!(s.selected().unwrap().name, "zzz");
        handle_key(&mut s, Key::Right);
        assert_eq!(s.browser.dir, root.join("zzz"));
        // Backspace with an empty filter is also "parent".
        handle_key(&mut s, Key::Backspace);
        assert_eq!(s.browser.dir, root);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn enter_opens_files_and_new_name_validates() {
        let mut s = fixture(false);
        assert_eq!(
            handle_key(&mut s, Key::Enter),
            Action::Open(PathBuf::from("/engram/user/projects/shomsky/Cargo.toml"))
        );
        handle_key(&mut s, Key::CtrlN);
        for c in "a/b".chars() {
            handle_key(&mut s, Key::Char(c));
        }
        assert_eq!(handle_key(&mut s, Key::Enter), Action::Continue);
        assert!(matches!(&s.mode, Mode::NewName { error: Some(_), .. }));
        for _ in 0..3 {
            handle_key(&mut s, Key::Backspace);
        }
        for c in "todo.md".chars() {
            handle_key(&mut s, Key::Char(c));
        }
        assert_eq!(
            handle_key(&mut s, Key::Enter),
            Action::Open(PathBuf::from("/engram/user/projects/shomsky/todo.md"))
        );
    }

    #[test]
    fn recent_strip_opens_by_number_and_enter() {
        let mut s = fixture(false);
        handle_key(&mut s, Key::CtrlR);
        assert_eq!(s.focus, Focus::Recent);
        assert_eq!(
            handle_key(&mut s, Key::Char('2')),
            Action::Open(PathBuf::from("/engram/user/projects/shomsky/src/repl.rs"))
        );
        handle_key(&mut s, Key::Right);
        handle_key(&mut s, Key::Right);
        handle_key(&mut s, Key::Right); // clamps at the last entry
        assert_eq!(
            handle_key(&mut s, Key::Enter),
            Action::Open(PathBuf::from("/engram/user/projects/shomsky/docs/sine.md"))
        );
        handle_key(&mut s, Key::Esc);
        assert_eq!(s.focus, Focus::Files);
    }

    #[test]
    fn image_mode_lists_only_dirs_and_images() {
        let dir = std::env::temp_dir().join(format!("edit-pick-img-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("photos"));
        for f in ["cat.PNG", "dog.jpg", "notes.md", "logo.jpeg"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let mut s = PickerState::with_kind(Kind::Image, dir.clone(), vec![]);
        let names: Vec<&str> = s.browser.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["..", "photos", "cat.PNG", "dog.jpg", "logo.jpeg"]);
        assert_eq!(handle_key(&mut s, Key::CtrlN), Action::Continue);
        assert_eq!(s.mode, Mode::Browse, "no new-file prompt when picking images");
        handle_key(&mut s, Key::Char('d'));
        assert_eq!(handle_key(&mut s, Key::Enter), Action::Open(dir.join("dog.jpg")));
        let _pin = pin(Theme::Harbor, Avatar::Navi);
        s.browser.dir = PathBuf::from("/engram/user/pictures");
        s.browser.filter.clear();
        s.browser.entries = vec![
            entry("..", true, 0, 0, 0),
            entry("photos", true, 4096, 90, 0o755),
            entry("cat.PNG", false, 812_330, 60 * 30, 0o644),
            entry("dog.jpg", false, 240_118, 12, 0o644),
            entry("logo.jpeg", false, 18_402, 60 * 24 * 40, 0o644),
        ];
        s.select(3);
        snap("picker_image_80x24", &mut s, 24, 80);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn help_closes_on_any_key() {
        let mut s = fixture(false);
        handle_key(&mut s, Key::F(1));
        assert_eq!(s.mode, Mode::Help);
        assert_eq!(handle_key(&mut s, Key::Char('x')), Action::Continue);
        assert_eq!(s.mode, Mode::Browse);
    }

    #[test]
    fn formatting_helpers() {
        assert_eq!(human_size(88), "88");
        assert_eq!(human_size(1_204), "1.2K");
        assert_eq!(human_size(71_833), "70K");
        assert_eq!(grouped(1_204), "1,204");
        assert_eq!(grouped(71_833), "71,833");
        assert_eq!(fmt_mtime(T0), "11-30 09:12");
        assert_eq!(fmt_mtime(0), "01-01 00:00");
        assert_eq!(perms(0o754), "rwxr-xr--");
    }
}
