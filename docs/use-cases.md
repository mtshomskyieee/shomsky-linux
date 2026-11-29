# AI research use cases

## Contents

- [Supported now](#supported-now)
  - [Lab notebook over one file](#lab-notebook-over-one-file)
  - [Watch a long CPU job without log spam](#watch-a-long-cpu-job-without-log-spam)
  - [Read a live page and pull a small extract](#read-a-live-page-and-pull-a-small-extract)
  - [Schedule the extract](#schedule-the-extract)
  - [Yes/no gate inside a script](#yesno-gate-inside-a-script)
  - [Plan, then approve](#plan-then-approve)
  - [Turn a repeated intent into a tested command](#turn-a-repeated-intent-into-a-tested-command)
  - [Talk to the model with no tools](#talk-to-the-model-with-no-tools)
  - [Replay without touching disk](#replay-without-touching-disk)
  - [Compare tool-call styles on a weak model](#compare-tool-call-styles-on-a-weak-model)
  - [See what the session actually ran](#see-what-the-session-actually-ran)
  - [Draft a file in a loop](#draft-a-file-in-a-loop)
  - [Steer the model with markdown, not weights](#steer-the-model-with-markdown-not-weights)
  - [Swap aliases on the same verbs](#swap-aliases-on-the-same-verbs)
- [Extrapolated (same tools)](#extrapolated-same-tools)
  - [Same script, several aliases](#same-script-several-aliases)
  - [Confidence calibration](#confidence-calibration)
  - [Context budget](#context-budget)
  - [Human approval vs auto](#human-approval-vs-auto)
  - [File memory instead of a long prompt](#file-memory-instead-of-a-long-prompt)
  - [Skill edits as the experiment](#skill-edits-as-the-experiment)
  - [Session traces as data](#session-traces-as-data)
  - [Offline after the GGUF is on disk](#offline-after-the-gguf-is-on-disk)
  - [Draft once, run smaller later](#draft-once-run-smaller-later)
  - [Novelty-filter calibration](#novelty-filter-calibration)
- [Fits a small laptop / strains it](#fits-a-small-laptop--strains-it)

Shomsky Linux is built for a small laptop with no GPU. The flagship image is
CPU-only Alpine; weights download once into a volume. Start at
`SHOMSKY_MODEL=tiny` (~400 MB, about 2 GB RAM) or step up to `qwen1.5` /
`gemma`. A 7B Q4 model wants about 8 GB. There is no fine-tune loop and no
hosted API. Cron jobs should be one short `ask` or one `quickyn`, not an
open SINE session. See [models.md](models.md).

This page has two layers. **Supported now** is what the image already runs.
**Extrapolated** composes those same tools into studies a researcher would
care about. Neither layer invents new features.

For the lab orientation (ingredients, first session, UX, pipelines), see
[writeup.md](writeup.md). For a short new-user path, see [welcome.md](welcome.md).

## Supported now

Each entry: the researcher question, the tools, the shape of a session, and
the small-laptop limit.

### Lab notebook over one file

**Question.** Can a local model answer from a single notes file without a
long chat prompt?

**Tools.** `shomagent read` / `readwrite` / `write` / `ask` / `talk`
([shomagent.md](shomagent.md)).

**Session.** Attach a document, write facts, ask one short question. The
answer prints as `#N > …`. Use `talk` when the question needs a few turns
aimed at that member only.

**Laptop limit.** One member, one short question. Documents past about
80,000 characters are excerpt-clipped for the model; the file on disk stays
whole. Prefer `tiny` and a small notes file.

### Watch a long CPU job without log spam

**Question.** Can the shell keep working while a process runs, and only
speak when something new matches a brief?

**Tools.** `shomagent watch "<cmd>" --tell-me "…"`, then `ask` / `talk` /
`pause` / `resume` / `stop`.

**Session.** Start the watcher, return to the prompt. A novel finding
interrupts between prompts. The same class of finding stays quiet for an
hour.

**Laptop limit.** The watched command itself competes for CPU with
inference. Keep `--tell-me` narrow so the summarizer is not called on every
line.

### Read a live page and pull a small extract

**Question.** Can a one-sentence ask over a live page produce a useful
extract (titles, a CSV row set)?

**Tools.** `shomagent web` / `ask` / `click` / `type` / `stop`. Worked
example: [sine-usecase.md](sine-usecase.md).

**Session.** Attach a URL, ask for a short extract, optionally click by
visible text, then stop the member.

**Laptop limit.** Chromium plus network is heavier than a notes file. Use
this when the study needs a page; keep the ask to one sentence and stop the
browser when done.

### Schedule the extract

**Question.** Can the same extract run after the researcher leaves the
prompt?

**Tools.** A job script under `/engram/user` plus `shomloop`
([shomloop.md](shomloop.md)). Draft with [SINE](sine.md) if you want
plan-then-approve.

**Session.** Write the script, `chmod +x`, run once by hand, then
`shomloop "daily at 4am" /engram/user/<job>.sh`. Confirm with
`shomloop list`; read output with `shomloop logs`.

**Laptop limit.** Each cron tick should be one short `ask` or one
`quickyn`. Do not open SINE from cron.

### Orchestrated topic watch (twice a day)

**Question.** Can a pipeline open a site, extract topics, gate on “anything
new?”, append a CSV, and log the outcome — with retries — without the
researcher watching?

**Tools.** [shomorchestrate](shomorchestrate.md) (`shomorc`) plus
[shomloop](shomloop.md). Draft with [SINE](sine.md) verb `shomorc` so the
TOML is written under `/engram/user/.shomorc/`. Image drop-in: `mts` at
`/etc/shomsky/shomorc.d/mts.toml` (michael-t-shomsky.org → `mts_store.csv` /
`mts_runs_log.md`).

**Session.** Ask `:sine` for the orchestration, or run
`shomorc run mts` then `shomorc schedule "twice a day" mts`. Confirm with
`shomloop list` and `shomorc logs mts`.

**Laptop limit.** Cron calls `shomorc run` only. Context between steps is
clipped; do not open SINE from cron.

### Yes/no gate inside a script

**Question.** Can a local model decide skip-or-continue with a confidence
score a script can branch on?

**Tools.** `quickyn` ([quickyn.md](quickyn.md)): stdout `yes 0.91` or
`no 0.42`; exit `0` / `1` / `2`.

**Session.** Call `quickyn "…" [file]` from a shell script. Treat exit `2`
as error; treat `1` as skip.

**Laptop limit.** Files over 1000 characters warn on stderr and are still
sent. On `tiny`, keep the file short or accept slow, thin answers.

### Plan, then approve

**Question.** What happens when the researcher must see the plan before
any tool runs?

**Tools.** `:sine` / bare `sine` ([sine.md](sine.md)). Closed verbs:
`shell`, a slice of `shomagent`, `top_commands`, `say`, `quickyn`,
`shomorc` for gated pipelines, plus `shomloop` via `shell` when the ask is
a one-command schedule.

**Session.** Send a request, read the plan, approve (or leave `auto` on).
Esc returns to the prompt.

**Laptop limit.** Planning burns tokens. Draft once on a capable-enough
alias, then hand the approved script to cron on `tiny`.

### Turn a repeated intent into a tested command

**Question.** Which natural-language asks should become named userland
commands?

**Tools.** `,` / `??` intent, confirm, save to `~/bin` with man page and
BATS ([learn.md](learn.md)). Optional `shomsky publish`.

**Session.** Prefix a line with `,`, run the plan, `[s]ave` when the test
passes.

**Laptop limit.** Planning needs a model that can emit a real shell
command. Prefer agent mode and a model that can plan; `tiny` is thinner
here than for a one-line `ask`.

### Talk to the model with no tools

**Question.** What does this GGUF say when the filesystem is out of scope?

**Tools.** `:chat` ([chat.md](chat.md)). Context meter and compactify
(Ctrl-A). The same meter appears in SINE and `shomagent talk`.

**Session.** Open `:chat`, send turns, watch `ctx N tok · est P%`,
compactify when the window fills.

**Laptop limit.** CPU first completion can take minutes. Compactify early
on a small window (`ENGRAM_CONTEXT_TOKENS`, default 32768).

### Replay without touching disk

**Question.** Can a session be studied again without writing the real
filesystem?

**Tools.** Hallucination mode ([shell-modes.md](shell-modes.md)). Session
JSON under `/engram/.hallucination_shell_history/` (host bind mount
survives `--rm`).

**Session.** `:mode hallucination`, choose resume or fresh. Builtins hit
an in-memory tree; unknown lines still go to the model.

**Laptop limit.** Same model cost as agent chat. Use when the study is the
dialogue and virtual FS, not real packages or files.

### Compare tool-call styles on a weak model

**Question.** Does this small model work better with native tool calls or
text patterns?

**Tools.** `ENGRAM_TOOL_STYLE=text|native|auto` (or `:tools` /
`engram.toml`). See [shell-modes.md](shell-modes.md) and
[models.md](models.md).

**Session.** Fix the prompt and the task, swap the style, compare whether
tools run.

**Laptop limit.** On `tiny`, start with `text`. Better still: put cron on
shell + `shomagent` / `quickyn` so the small model never has to emit tool
JSON.

### See what the session actually ran

**Question.** What commands did this researcher (or this agent) really
invoke?

**Tools.** `:top` and the cmdfreq MCP ([mcp.md](mcp.md)).

**Session.** Work in agent mode, then `:top` or ask for the top commands.
MCP stays stdio; no ports.

**Laptop limit.** Negligible. Useful as a session trace next to
hallucination JSON and `shomloop logs`.

### Draft a file in a loop

**Question.** Can a generative loop improve a draft file without a long
chat prompt?

**Tools.** `shomagent dream` / `dream seed` / `refine idea`
([shomagent.md](shomagent.md)).

**Session.** Open the loop on a path (defaults `dream.md` / `idea.md`),
optionally seed, leave with `quit`.

**Laptop limit.** Each beat is a model call on CPU. Keep the file short;
stop when the draft stops changing.

### Steer the model with markdown, not weights

**Question.** How much behavior can a skill file change without training?

**Tools.** Skills under `/engram/skills` ([engram.md](engram.md)).
`always_load` vs on-demand `load_skill`.

**Session.** Edit or add a skill, restart or reload as documented, rerun
the same ask.

**Laptop limit.** Skills cost context. Prefer short manuals; load on
demand when the window is small.

### Swap aliases on the same verbs

**Question.** How does answer quality change when only the GGUF changes?

**Tools.** `SHOMSKY_MODEL` aliases in [models.md](models.md): `tiny`,
`qwen1.5`, `gemma`, `llama`, `qwen3`, up through 7B when RAM allows.

**Session.** Same script or same `ask`. Change the alias (and wait for
model load). Compare answers.

**Laptop limit.** Small laptop: `tiny` through roughly 3B-class. 7B Q4
wants about 8 GB. First load after a swap can take minutes on CPU.

## Extrapolated (same tools)

These are research scenarios composed from the verbs above. Nothing new has
to ship for a researcher to try them.

### Same script, several aliases

Fix a one-sentence `ask` over a notes file or a short page extract. Run it
under `tiny`, then `qwen1.5`, then `gemma`. Score usefulness by hand. The
question under study is how small a local model can drive a useful `ask`
when the file is already attached.

### Confidence calibration

On a `shomloop` cadence, call `quickyn` over a notes file and append
`timestamp,yes|no,score` to a CSV. Later, label a sample by hand. The study
is whether the confidence number tracks the researcher’s judgment on CPU
`tiny`.

### Context budget

Fill `:chat` or `shomagent talk` until the meter climbs. Compactify. Note
when answers thin out. Change `ENGRAM_CONTEXT_TOKENS` and repeat. Same
meter language across chat, SINE, and talk makes the comparison fair.

### Human approval vs auto

Take a fixed task (light: notes digest; heavy: headlines job in
[sine-usecase.md](sine-usecase.md)). Run it once with SINE’s default
plan-then-approve, once with `auto` on. Measure mistakes and time-to-done
on a small laptop where each plan step is slow.

### File memory instead of a long prompt

Keep facts in a `readwrite` document. Each cron tick attaches and asks one
question. Compare that to stuffing the same facts into a growing `:chat`
transcript. On a small context window, the file-backed loop is the more
plausible design.

### Skill edits as the experiment

Change one skill markdown, keep the model and the ask fixed, rerun. No
training step. The independent variable is the manual text; the dependent
variable is whether the shell or the agent still does the right thing.

### Session traces as data

Treat hallucination session JSON, `:top` / cmdfreq, and `shomloop logs` as
the run record for a study. A paper-style notebook can cite those paths
instead of a hosted chat export.

### Offline after the GGUF is on disk

After the first download into `shomsky-models`, disconnect the network (or
work without it). Inference and local files still run. Page watches will
not; that boundary is itself a useful control in a study of “local-only”
pipelines.

### Draft once, run smaller later

Draft and approve a job in SINE on a larger alias (or on a machine with more
RAM). Point `shomloop` at the script and switch the container to `tiny`, or
leave cron with `quickyn` as the only model call. The planner and the
scheduled model need not be the same.

### Novelty-filter calibration

On a machine that is also the only terminal, watch a noisy command with
different `--tell-me` briefs. Count interrupts per hour and how often the
finding was worth the interruption. The one-hour quiet period for the same
class of finding is part of the design under test.

## Fits a small laptop / strains it

| Fits | Strains |
|------|---------|
| Notes file, `ask`, `talk` | Chromium page watches left open |
| `quickyn` gates in a daily script | 7B weights on ≤8 GB RAM |
| `:chat` with early compactify | Multi-step SINE planning on every cron tick |
| learn → `~/bin` for a repeated shell line | Watching a heavy compile while also sampling the model |
| `shomloop` + one short model call per tick | Long `dream` / `refine` loops without stopping |

The research bet is spelled out in [writeup.md](writeup.md): draft with the
interactive UX, then let cron run a narrow script on a small local model.
Further reading: [welcome.md](welcome.md), [shomagent.md](shomagent.md),
[shomloop.md](shomloop.md), [shomorchestrate.md](shomorchestrate.md),
[quickyn.md](quickyn.md), [sine.md](sine.md),
[models.md](models.md).
