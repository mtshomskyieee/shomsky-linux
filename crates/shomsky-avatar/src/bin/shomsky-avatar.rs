//! shomsky-avatar — turn any PNG/JPEG into a theme-friendly terminal avatar.
//!
//! ```text
//! shomsky-avatar import <image> [--name NAME] [--mode auto|cutout|card] [--busy IMAGE] [--force]
//! shomsky-avatar busy <name> <image> [--mode auto|cutout|card]
//! shomsky-avatar preview <image> --out DIR        # cutout.txt + card.txt + JSON on stdout
//! shomsky-avatar list
//! shomsky-avatar remove <name>
//! ```
//!
//! Imports land in `$ENGRAM_USER_DIR/.avatars/<name>/` (see ADR-0018) and
//! show up in `:menu` → Theme. `cat rest.txt` prints the avatar in any
//! 256-colour terminal.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use shomsky_avatar::art::{self, Art};
use shomsky_avatar::convert::{self, Assessment, Confidence, MaskOpts, Score, Work};
use shomsky_avatar::store;
use shomsky_avatar::{COLS, ROWS};

const USAGE: &str = "\
usage:
  shomsky-avatar import <image> [--name NAME] [--mode auto|cutout|card] [--busy IMAGE] [--force]
  shomsky-avatar busy <name> <image> [--mode auto|cutout|card]
  shomsky-avatar preview <image> --out DIR
  shomsky-avatar list
  shomsky-avatar remove <name>

modes: cutout removes the backdrop; card keeps the whole picture;
       auto (default) picks cutout unless the cutout looks unreliable.
avatars live in $ENGRAM_USER_DIR/.avatars (override: SHOMSKY_AVATAR_DIR).";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Auto,
    Cutout,
    Card,
}

impl Mode {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "auto" => Ok(Mode::Auto),
            "cutout" => Ok(Mode::Cutout),
            "card" => Ok(Mode::Card),
            _ => Err(format!("unknown mode '{s}' (auto|cutout|card)")),
        }
    }

    fn resolve(self, a: &Assessment) -> Mode {
        match self {
            Mode::Auto if a.confidence == Confidence::Low => Mode::Card,
            Mode::Auto => Mode::Cutout,
            m => m,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Cutout => "cutout",
            Mode::Card => "card",
        }
    }
}

struct Args {
    positional: Vec<String>,
    name: Option<String>,
    mode: Mode,
    busy: Option<PathBuf>,
    out: Option<PathBuf>,
    force: bool,
}

fn parse_args(raw: &[String]) -> Result<Args, String> {
    let mut a = Args {
        positional: Vec::new(),
        name: None,
        mode: Mode::Auto,
        busy: None,
        out: None,
        force: false,
    };
    let mut it = raw.iter();
    while let Some(s) = it.next() {
        let mut val = |flag: &str| it.next().cloned().ok_or(format!("{flag} needs a value"));
        match s.as_str() {
            "--name" => a.name = Some(val("--name")?),
            "--mode" => a.mode = Mode::parse(&val("--mode")?)?,
            "--busy" => a.busy = Some(PathBuf::from(val("--busy")?)),
            "--out" => a.out = Some(PathBuf::from(val("--out")?)),
            "--force" => a.force = true,
            f if f.starts_with("--") => return Err(format!("unknown flag {f}")),
            _ => a.positional.push(s.clone()),
        }
    }
    Ok(a)
}

fn load(path: &Path) -> Result<Work, String> {
    if !path.is_file() {
        return Err(format!("{}: no such file", path.display()));
    }
    convert::load(path, &MaskOpts::default())
}

fn subject_box(work: &Work) -> Result<(u32, u32, u32, u32), String> {
    convert::bbox(&work.mask, work.w).ok_or_else(|| "could not find a subject".to_string())
}

fn render(work: &Work, mode: Mode, crop: Option<(u32, u32, u32, u32)>) -> Result<Art, String> {
    match mode {
        Mode::Card => Ok(convert::render_card(work, COLS, ROWS)),
        _ => Ok(convert::render_cutout(work, crop.map_or_else(|| subject_box(work), Ok)?, COLS, ROWS)),
    }
}

fn score_json(s: Score) -> serde_json::Value {
    let r = |v: f32| if v.is_finite() { (v * 1000.0).round() / 1000.0 } else { 0.0 };
    serde_json::json!({ "iou": r(s.iou), "de": r(s.de), "ssim": r(s.ssim) })
}

fn write_art(path: &Path, a: &Art) -> Result<(), String> {
    std::fs::write(path, art::to_text(a)).map_err(|e| format!("{}: {e}", path.display()))
}

/// `preview`: both renderings + guidance, for the shell's import screen.
fn cmd_preview(a: &Args) -> Result<(), String> {
    let [img] = a.positional.as_slice() else {
        return Err("preview needs one image".into());
    };
    let out = a.out.clone().ok_or("preview needs --out DIR")?;
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let work = load(Path::new(img))?;
    let assessment = convert::assess(&work);
    let cutout = render(&work, Mode::Cutout, None)?;
    let card = render(&work, Mode::Card, None)?;
    write_art(&out.join("cutout.txt"), &cutout)?;
    write_art(&out.join("card.txt"), &card)?;
    let v = serde_json::json!({
        "cutout": out.join("cutout.txt"),
        "card": out.join("card.txt"),
        "confidence": assessment.confidence.as_str(),
        "reasons": assessment.reasons,
        "coverage": (assessment.coverage * 1000.0).round() / 1000.0,
        "recommended": Mode::Auto.resolve(&assessment).as_str(),
        "score": score_json(convert::score(&cutout, &work)),
        "suggested_name": store::suggest_name(Path::new(img)),
    });
    println!("{v}");
    Ok(())
}

fn cmd_import(a: &Args) -> Result<(), String> {
    let [img] = a.positional.as_slice() else {
        return Err("import needs one image".into());
    };
    let img = PathBuf::from(img);
    let name = a.name.clone().unwrap_or_else(|| store::suggest_name(&img));
    store::validate_name(&name)?;
    let root = store::root();
    let dir = store::dir_for(&root, &name);
    if dir.join("rest.txt").exists() && !a.force {
        return Err(format!("'{name}' already exists (use --force to replace)"));
    }
    let rest = load(&img)?;
    let assessment = convert::assess(&rest);
    let mode = a.mode.resolve(&assessment);
    let busy = a.busy.as_deref().map(load).transpose()?;
    // Shared crop keeps the character still across the pose swap.
    let crop = match (&busy, mode) {
        (Some(b), Mode::Cutout) if b.w == rest.w && b.h == rest.h => {
            Some(convert::union(subject_box(&rest)?, subject_box(b)?))
        }
        _ => None,
    };
    let rest_art = render(&rest, mode, crop)?;
    let busy_art = busy.as_ref().map(|b| render(b, mode, crop)).transpose()?;

    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    write_art(&dir.join("rest.txt"), &rest_art)?;
    let _ = std::fs::remove_file(dir.join("busy.txt"));
    if let Some(b) = &busy_art {
        write_art(&dir.join("busy.txt"), b)?;
    }
    let score = convert::score(&rest_art, &rest);
    let meta = serde_json::json!({
        "name": name,
        "source": img,
        "busy_source": a.busy,
        "mode": mode.as_str(),
        "confidence": assessment.confidence.as_str(),
        "reasons": assessment.reasons,
        "score": score_json(score),
        "cols": COLS,
        "rows": ROWS,
    });
    let meta_s = serde_json::to_string_pretty(&meta).unwrap_or_default();
    std::fs::write(dir.join("avatar.json"), meta_s).map_err(|e| e.to_string())?;
    println!(
        "imported {name} ({}, cutout confidence {}) → {}",
        mode.as_str(),
        assessment.confidence.as_str(),
        dir.display()
    );
    Ok(())
}

fn cmd_busy(a: &Args) -> Result<(), String> {
    let [name, img] = a.positional.as_slice() else {
        return Err("busy needs <name> <image>".into());
    };
    let root = store::root();
    store::load(&root, name).ok_or(format!("no imported avatar named '{name}'"))?;
    let dir = store::dir_for(&root, name);
    let work = load(Path::new(img))?;
    // Default to the rest pose's mode so both poses match.
    let stored_mode = std::fs::read_to_string(dir.join("avatar.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v["mode"].as_str().and_then(|m| Mode::parse(m).ok()));
    let mode = match a.mode {
        Mode::Auto => stored_mode.unwrap_or_else(|| Mode::Auto.resolve(&convert::assess(&work))),
        m => m,
    };
    write_art(&dir.join("busy.txt"), &render(&work, mode, None)?)?;
    println!("added busy pose to {name} ({})", mode.as_str());
    Ok(())
}

fn cmd_list() -> Result<(), String> {
    let root = store::root();
    let all = store::list(&root);
    if all.is_empty() {
        println!("no imported avatars in {}", root.display());
    }
    for s in all {
        let poses = if s.busy.is_some() { "rest+busy" } else { "rest" };
        println!("{:<24} {poses}", s.name);
    }
    Ok(())
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = raw.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let args = match parse_args(rest) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("shomsky-avatar: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let res = match cmd.as_str() {
        "import" => cmd_import(&args),
        "busy" => cmd_busy(&args),
        "preview" => cmd_preview(&args),
        "list" => cmd_list(),
        "remove" | "rm" => match args.positional.as_slice() {
            [name] => store::remove(&store::root(), name).map(|_| println!("removed {name}")),
            _ => Err("remove needs <name>".into()),
        },
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command '{other}'\n\n{USAGE}")),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("shomsky-avatar: {e}");
            ExitCode::FAILURE
        }
    }
}
