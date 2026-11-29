//! Append a planned run and rewrite crontab.

use anyhow::{bail, Context, Result};

use crate::cron::{ensure_crond, log_dir, sync_crontab};
use crate::schedule::parse_frequency;
use crate::store::{default_ledger_path, load, next_id, now_stamp, save, PlannedRun};

/// Parse `frequency`, append an enabled row, rewrite crontab, start crond.
///
/// Returns the new row id and the compiled cron expression.
pub fn schedule(frequency: &str, command: &str) -> Result<(u32, String)> {
    let command = command.trim();
    if command.is_empty() {
        bail!("missing command");
    }
    let cron = parse_frequency(frequency)?;
    let path = default_ledger_path();
    let mut runs = load(&path)?;
    let id = next_id(&runs);
    runs.push(PlannedRun {
        id,
        enabled: true,
        frequency: frequency.trim().to_string(),
        cron: cron.clone(),
        command: command.to_string(),
        created_at: now_stamp(),
    });
    save(&path, &runs)?;
    sync_crontab(&runs).context("ledger saved; crontab update failed")?;
    ensure_crond(&log_dir())?;
    Ok((id, cron))
}
