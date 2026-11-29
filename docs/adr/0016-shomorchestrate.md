# ADR-0016: shomorchestrate synchronous pipelines

- **Status:** Accepted
- **Date:** 2026-11-29

## Context

Operators can spin members with [ADR-0007](0007-shomagent-background-crew.md),
schedule shell commands with [ADR-0013](0013-shomloop.md), and gate with
[ADR-0009](0009-quickyn-yes-no.md). They still lack a first-party way to run a
**synchronous** multi-step pipeline with clipped context between steps, per-step
retries that consult quickyn, and a durable file `:sine` can write without
hand-authored TOML.

Related: [ADR-0014](0014-sine-assistant.md), [docs/shomorchestrate.md](../shomorchestrate.md).

## Decision

Ship a first-party **`shomorchestrate`** binary (symlink **`shomorc`**) at the
same layer as `quickyn` / `shomloop`:

| Surface | Behavior |
|---------|----------|
| `shomorc run <name\|file.toml>` | Run steps in order; exit 0/1 |
| `shomorc check` / `list` / `logs` | Validate; inventory (steps, schedule link, last run); last run log |
| `shomorc schedule "<freq>" <name>` | Ledger row via `shomloop::schedule` → `shomorc run <name>` |
| `:sine` verb `shomorc` | Nested JSON steps → write `/engram/user/.shomorc/<name>.toml`, optional run + schedule |
| `:menu` → **shomorc** | List pipelines; Enter → run / check / logs / schedule |
| `:sine` left pane **shomorcs:** | Known pipelines with step count and schedule hint |

- Workspace crate **`crates/shomorchestrate/`** (lib + CLI). The shell and SINE
  call the lib; crontab calls the binary.
- Closed step kinds: `shomagent`, `shell`, `quickyn`, `append`. Unknown kind is
  an error. `{stepid}` in a `shomagent` command binds to `shomagent#N` from that
  earlier step’s stdout.
- Context savings: full step output on disk under `~/.shomorc/runs/…`; model
  calls see only declared `input` excerpts (`max_chars` / `quickyn_chars`).
- Retries: exponential backoff; obvious transient failures retry; others ask
  quickyn “worth retrying?”; after N tries the step fails. Later `when=always`
  steps (log, stop) still run.
- Search dirs (first name wins): `/engram/user/.shomorc`, `$SHOMORC_HOME` or
  `~/.shomorc`, `/etc/shomsky/shomorc.d` (ships `mts.toml`).
- `shomloop` gains phrases `twice a day` / `twice daily` → `0 8,20 * * *`, and
  a lib `schedule(frequency, command)` shared with `shomorc schedule`.

## Consequences

- A PR that adds a step kind or changes the SINE `shomorc` args shape updates
  this ADR and [ADR-0014](0014-sine-assistant.md) in the same change set.
- Scheduled runs do not need SINE open; they invoke `/usr/local/bin/shomorc`.
- Hand-written TOML remains valid; `:sine` is the preferred authoring path.
