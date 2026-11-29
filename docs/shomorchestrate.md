# shomorchestrate / shomorc

Synchronous agent pipelines: clipped context between steps, per-step retries
that consult [quickyn](quickyn.md), and `shomagent` commands with `{step}` id
binding. The binary is installed as `shomorchestrate`; `shomorc` is a symlink.

See [ADR-0016](adr/0016-shomorchestrate.md). Prefer authoring with
[`:sine`](sine.md) (verb `shomorc`) so you do not hand-write TOML.

## Usage

```bash
shomorc list
shomorc run mts
shomorc check mts
shomorc logs mts
shomorc schedule "twice a day" mts
```

`shomorc list` prints every pipeline (steps, kinds, linked shomloop schedule if
any, last run stamp) — same review role as `shomloop list`.

`:menu` → **shomorc** lists pipelines. Enter on one, then **[r]**un,
**[c]**heck, **[l]**ogs, or **[s]**chedule. `:sine` shows them under
**shomorcs:** in the left pane.

## Pipeline file

Search order for a bare name (first match wins):

1. `/engram/user/.shomorc/<name>.toml` (SINE writes here)
2. `$SHOMORC_HOME` or `~/.shomorc/<name>.toml`
3. `/etc/shomsky/shomorc.d/<name>.toml` (image drop-ins, including `mts`)

Closed step kinds: `shomagent`, `shell`, `quickyn`, `append`.

| Kind | Fields | Notes |
|------|--------|-------|
| `shomagent` | `command` | Runs `shomagent <command>`. `{open}` becomes the member id from an earlier step’s `shomagent#N` line |
| `shell` | `command` | `sh -c` |
| `quickyn` | `question`, `input` | Yes/no gate; clipped inputs |
| `append` | `dest`, optional `src` / `body` | `src = "new_rows"` appends title diffs vs a store CSV |

`when` is `always`, `<step>:yes`, or `<step>:no`. After a required step fails,
only later `always` steps still run (so log + `stop` still fire).

## Context and retries

Full step output lands under `~/.shomorc/runs/<name>/<stamp>/`. The next model
call sees only declared `input` excerpts (`max_chars` / `quickyn_chars`).

Each step retries up to `retry.tries` with exponential backoff. Timeouts and
connection errors retry immediately; other failures ask quickyn whether to
retry. After N tries the step fails.

## Twice a day

[shomloop](shomloop.md) accepts `twice a day` / `twice daily` (`0 8,20 * * *`).
`shomorc schedule` appends a ledger row whose command is `shomorc run <name>`.

## Example: mts topics

Shipped as `/etc/shomsky/shomorc.d/mts.toml`: open
https://michael-t-shomsky.org, ask for top topics, quickyn whether any are new,
append to `mts_store.csv`, always append `mts_runs_log.md`, then stop the
member.

```bash
shomorc run mts
shomorc schedule "twice a day" mts
```

Or ask `:sine` to build the same orchestration (it writes the TOML under
`/engram/user/.shomorc/`).
