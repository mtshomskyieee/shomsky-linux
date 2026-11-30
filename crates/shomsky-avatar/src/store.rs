//! On-disk layout for imported avatars (ADR-0018). Image-free, so the shell
//! can list and load imports without linking a decoder.
//!
//! ```text
//! $ENGRAM_USER_DIR/.avatars/<name>/
//!     rest.txt      half-block art (required)
//!     busy.txt      optional second pose (shown while SINE works)
//!     avatar.json   provenance: source file, mode, scores (written by the CLI)
//! ```

use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_NAME: usize = 24;
/// Names the built-in presets use; imports may not shadow them.
pub const RESERVED: &[&str] = &[
    "navi", "harbor", "coffee", "laptop", "mana", "mana-flame", "flame", "leaf", "classic",
    "bunny",
];

/// Imported avatars live here (`SHOMSKY_AVATAR_DIR` overrides).
pub fn root() -> PathBuf {
    if let Some(d) = std::env::var_os("SHOMSKY_AVATAR_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let user = std::env::var("ENGRAM_USER_DIR").unwrap_or_else(|_| "/engram/user".into());
    PathBuf::from(user).join(".avatars")
}

/// `Err(reason)` unless `name` is 1–24 chars of `[a-z0-9_-]`, starts with a
/// letter or digit, and is not a preset name.
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("name is empty".into());
    }
    if name.len() > MAX_NAME {
        return Err(format!("name longer than {MAX_NAME} characters"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err("use lowercase letters, digits, '-' or '_'".into());
    }
    if !name.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return Err("name must start with a letter or digit".into());
    }
    if RESERVED.contains(&name) {
        return Err(format!("'{name}' is a built-in avatar"));
    }
    Ok(())
}

/// Suggest a valid name from an image path (`My Cat.PNG` → `my-cat`).
pub fn suggest_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut out = String::new();
    for c in stem.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let mut out: String = out.trim_matches('-').chars().take(MAX_NAME).collect();
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        out = "avatar".into();
    }
    if RESERVED.contains(&out.as_str()) {
        out = format!("my-{out}");
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub name: String,
    pub rest: String,
    pub busy: Option<String>,
}

pub fn dir_for(root: &Path, name: &str) -> PathBuf {
    root.join(name)
}

/// Load one imported avatar (`None` if missing or invalid).
pub fn load(root: &Path, name: &str) -> Option<Stored> {
    validate_name(name).ok()?;
    let dir = dir_for(root, name);
    let rest = fs::read_to_string(dir.join("rest.txt")).ok()?;
    if rest.trim().is_empty() {
        return None;
    }
    let busy = fs::read_to_string(dir.join("busy.txt"))
        .ok()
        .filter(|b| !b.trim().is_empty());
    Some(Stored {
        name: name.to_string(),
        rest,
        busy,
    })
}

/// All imported avatars, sorted by name.
pub fn list(root: &Path) -> Vec<Stored> {
    let mut out: Vec<Stored> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| load(root, &e.file_name().to_string_lossy()))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn remove(root: &Path, name: &str) -> Result<(), String> {
    validate_name(name)?;
    let dir = dir_for(root, name);
    if !dir.join("rest.txt").is_file() {
        return Err(format!("no imported avatar named '{name}'"));
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_validated_and_suggested() {
        assert!(validate_name("my-cat_2").is_ok());
        assert!(validate_name("Cat").is_err());
        assert!(validate_name("-cat").is_err());
        assert!(validate_name("navi").is_err());
        assert!(validate_name(&"a".repeat(25)).is_err());
        assert_eq!(suggest_name(Path::new("/x/My Cat (1).PNG")), "my-cat-1");
        assert_eq!(suggest_name(Path::new("leaf.jpg")), "my-leaf");
        assert_eq!(suggest_name(Path::new("___.png")), "avatar");
    }

    #[test]
    fn list_load_remove_round_trip() {
        let root = std::env::temp_dir().join(format!("avatar-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("cat")).unwrap();
        fs::write(root.join("cat/rest.txt"), "█\n").unwrap();
        fs::create_dir_all(root.join("BAD")).unwrap();
        fs::write(root.join("BAD/rest.txt"), "█\n").unwrap();
        fs::create_dir_all(root.join("empty")).unwrap();
        let all = list(&root);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "cat");
        assert!(all[0].busy.is_none());
        remove(&root, "cat").unwrap();
        assert!(list(&root).is_empty());
        assert!(remove(&root, "cat").is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
