//! Golden snapshots for `Canvas` screens (test-only). See ADR-0017.
//!
//! `assert_snapshot("picker_80x24", &canvas)` compares `canvas.to_styled()`
//! against `tests/snapshots/tui/picker_80x24.txt`. Run
//! `UPDATE_SNAPSHOTS=1 cargo test` to (re)write goldens. Every call also
//! drops `target/tui-snapshots/<name>.ansi` so `tools/tuisnap` can render the
//! frame to PNG for visual review.

use std::path::PathBuf;

use crate::chrome::{self, Avatar, Canvas, Theme};
use crate::ui;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn golden_dir() -> PathBuf {
    root().join("tests").join("snapshots").join("tui")
}

fn ansi_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("target"))
        .join("tui-snapshots")
}

/// Pin global render inputs (theme, avatar, forced color) for the lifetime of
/// the returned guard. Holds the shared theme/env lock so tests don't race.
pub struct Pinned {
    _lock: std::sync::MutexGuard<'static, ()>,
}

pub fn pin(theme: Theme, avatar: Avatar) -> Pinned {
    let lock = chrome::theme_env_lock()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    chrome::set_active(theme);
    chrome::set_active_avatar(avatar);
    ui::force_color(Some(true));
    Pinned { _lock: lock }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        ui::force_color(None);
    }
}

pub fn assert_snapshot(name: &str, canvas: &Canvas) {
    let dir = ansi_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(format!("{name}.ansi")), canvas.to_ansi());

    let actual = canvas.to_styled();
    let path = golden_dir().join(format!("{name}.txt"));
    let update = std::env::var_os("UPDATE_SNAPSHOTS").is_some_and(|v| !v.is_empty());
    match std::fs::read_to_string(&path) {
        Ok(expected) if expected == actual => {}
        Ok(_) | Err(_) if update => {
            std::fs::create_dir_all(golden_dir()).expect("create snapshot dir");
            std::fs::write(&path, &actual).expect("write snapshot");
        }
        Ok(expected) => panic!(
            "snapshot `{name}` differs from {}\n\
             (rerun with UPDATE_SNAPSHOTS=1 to accept)\n--- expected\n{}\n--- actual\n{}",
            path.display(),
            plain_part(&expected),
            canvas.to_plain()
        ),
        Err(_) => panic!(
            "missing snapshot {} — run UPDATE_SNAPSHOTS=1 cargo test\n{}",
            path.display(),
            canvas.to_plain()
        ),
    }
}

fn plain_part(s: &str) -> &str {
    s.split("\n--- styles ---\n").next().unwrap_or(s)
}
