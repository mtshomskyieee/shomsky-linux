# Shomsky Linux — research writeup

Shomsky Linux is an AI and command-line research platform. The unit of work
is a small Alpine container whose linux shell is a local model, and whose
other verbs are ordinary programs the model and the researcher can both call.

The goal is a bench where someone can study that combination: a model that
stays on the machine, a real shell that does not wait on the model for `ls`,
background agents that only interrupt when something is new, and pipelines
that keep running after the person leaves the prompt. The same verbs are
meant to be tried on a workstation and then narrowed until they fit a smaller
CPU and a smaller model.

This page is the orientation. Command detail lives in the linked docs.

## Ingredients already on the image

The container is the lab. Weights are not baked in; the first start downloads
a GGUF into `/engram/models` and serves it with mistral.rs on
`127.0.0.1:1234`. The shell owns tools, so the model cannot change its own
mode. See [ADR-0001](adr/0001-alpine-llm-linux-shell.md).

| Piece | What it gives the researcher |
|-------|------------------------------|
| [`engram-shell`](shell-modes.md) | The prompt. Agent mode runs real tools. Hallucination mode is an in-memory shell with no disk writes. Root mode is BusyBox with the model off. |
| [shomagent](shomagent.md) | Background members: a watched process, a document, or a live page. `ask` and `talk` are aimed at one member. Findings show up between prompts. |
| [shomloop](shomloop.md) | A phrase (`daily at 4am`, `hourly`, `twice a day`) becomes a crontab line. The ledger is `~/.loop/planned_runs.csv`. |
| [shomorchestrate](shomorchestrate.md) | Synchronous pipelines (`shomorc`): clipped context, retries, `shomagent` steps. `:sine` writes the TOML. |
| [quickyn](quickyn.md) | One yes/no plus a confidence score. Exit `0` / `1` so a script can branch. |
| [learn](learn.md) | A `,` or `??` line is intent. The shell shows a real command, runs it after confirm, and can install it under `~/bin` with a man page and a BATS test. |
| [SINE](sine.md) | Plan, then approve. It composes `shell`, `shomagent`, `quickyn`, `shomloop`, and `shomorc` instead of inventing a new tool surface. |
| [`:chat`](chat.md) | Framed talk with the current model. No tools. Useful when the question is the model, not the filesystem. |
| [Skills](engram.md) and [MCP](mcp.md) | Markdown manuals under `/engram/skills`, plus stdio tool servers (command frequency ships first). Nothing listens on a port. |
| [Models](models.md) | Aliases from `tiny` (~400 MB, about 2 GB RAM) up through 7B Q4 weights. `ENGRAM_TOOL_STYLE=text` is the path for models that cannot emit native tool calls. |

`shomsky publish` turns a learned command into a local apk. The distro can
grow userland from a session, which is part of the research surface: what
should stay a one-off shell line, and what should become a named command.

## First session

Start with a small model so the bench comes up on a modest machine. From a
checkout:

```bash
./choose_llm.sh          # writes SHOMSKY_MODEL into .env; pick tiny or qwen1.5
./start-shomsky-linux-shell.sh
```

Or from the published image:

```bash
mkdir -p engram/user
docker run -it --rm \
  -p 127.0.0.1:1337:1337 \
  -v shomsky-models:/engram/models \
  -v "$PWD/engram/user:/engram/user" \
  -w /engram/user \
  -e SHOMSKY_HOST_UID="$(id -u)" -e SHOMSKY_HOST_GID="$(id -g)" \
  -e SHOMSKY_MODEL=tiny \
  -e ENGRAM_TOOL_STYLE=text \
  ghcr.io/mtshomskyieee/shomsky-linux:latest
```

The working tree is `/engram/user`, bind-mounted so notes and job scripts
survive `--rm`. Hallucination sessions, if you use that mode, persist under
`./.hallucination_shell_history`. CPU cold start can take minutes; the shell
prompt is the signal that inference is up. Leave with `:exit` or Ctrl-D.

Once the prompt is up, these five steps exercise the platform without
building anything new:

1. Type `:menu`. Walk Modes, shomagent, shomloop, and System. Esc returns to
   the prompt. This is the map of the UX.
2. Stay in **agent** mode. `ls` and `pwd` should return immediately. A
   sentence goes to the model. `:mode hallucination` is the safe replay
   sandbox when a study must not touch the disk.
3. Attach a notebook and ask it something narrow:

   ```bash
   shomagent readwrite notes.md
   shomagent write 1 "the bench is /engram/user"
   shomagent ask 1 "where is the bench?"
   ```

4. Open `:chat` for a tool-free turn, or `:sine` if the next step should be
   a plan you approve before it runs.
5. When a plan is worth repeating, save it as a script under `/engram/user`
   and register it with `shomloop`. The Hacker News headlines scenario in
   [sine-usecase.md](sine-usecase.md) is the worked example.

`:shomagent` (or `:agents`) lists members from the prompt. `:top` shows the
commands this shell has actually run, which is a useful trace when the
subject of the study is the researcher.

## UX you can walk today

### The prompt

The default face is a line you can treat as a shell or as a question.
Shell-shaped input runs in BusyBox and does not wait on the model.
Natural language goes to the current GGUF. `cd` sticks in agent and root
mode. Interactive programs (`top`, editors) take the TTY and stay out of
the transcript.

`:menu` / `:m` is the slip-in hub: editor, learn, modes, packages, saved
scripts, shomagent, shomloop, system (`:emerge`, `:chat`, `:quickyn`,
`:model`, `:skills`), web, and theme. Arrow keys or `hjkl`, Enter to open,
Esc to back out.

`:emerge` parks the container prompt and continues the same session in a
browser at <http://localhost:1337>. Mode, cwd, and conversation carry over.
Ctrl-C on the container TTY brings the prompt back. The port is bound to
`127.0.0.1` only.

### Talk, then plan

`:chat` is a framed transcript with the local model and no tools. The title
shows a context meter (`ctx N tok · est P%`) against `ENGRAM_CONTEXT_TOKENS`
(default 32768). Compactify (Ctrl-A) folds the dialogue into one summary
when a small window fills up. That meter is the same idea SINE and
`shomagent talk` use, so a study of context pressure can use any of them.

`:sine` (or bare `sine`) is the working screen for a longer task. The left
side is a brand avatar plus agents, loops due within a day, and files this
session touched. The right side is the plan log above the chat. You send
with Ctrl-S (or Enter on a one-line draft). Default is plan-then-approve:
nothing runs until you accept the plan. Ctrl-A turns auto on when the study
is about unattended steps. Esc saves and returns to the prompt. `e` on a
selected file opens the split editor (file left, model right).

SINE’s closed verb list is intentional. A research session should be able
to say which programs ran. Today those are `shell`, a slice of `shomagent`,
`top_commands`, `say`, and `quickyn`, plus `shomloop` when the ask is a
schedule. The headlines walkthrough shows the shape: write a job script,
`chmod +x`, run it once, then `shomloop "daily at 4am" /engram/user/<job>.sh`.

### Agents beside the prompt

`shomagentd` is already running when the shell starts. A member is a
process watch, a document, or a headless Chromium page.

```bash
shomagent watch "npm run dev" --tell-me "when a request 500s, with the stack trace"
shomagent web https://news.ycombinator.com
shomagent ask 1 "what are the top story titles?"
shomagent click 1 "Show HN: My cool project"
```

Long output stays in a ring. The prompt is interrupted only when the
novelty filter decides a finding matches `--tell-me`, and the same class of
finding stays quiet for an hour. `talk 1` is a conversation aimed at that
member; `:q` leaves it. `dream` and `refine idea` are generative loops over
a file when the subject is a draft rather than a process.

Inside the shell, `:menu` → **shomagent** does the same attaches without
remembering the flags.

### Intent into a command

```text
$ , show the five largest files here as a table
  ⟡ plan:
      find . -type f -printf '%s\t%p\n' | sort -rn | head -5 | column -t
  [r]un / [e]dit / [q]uit?
```

Run, then `[s]ave`. A passing BATS test is what installs `~/bin/<name>`.
That is the path from a research note (“I keep asking for this”) to a
command another session can call without the model.

`quickyn "ship this?" notes.md` is the small decision primitive. Scripts
read the exit code. A file over 1000 characters warns on stderr and is
still sent, so the researcher can see when “quick” stopped being quick.

## Pipelines on smaller devices

The interesting research bet is that a pipeline does not need the
interactive planner on every tick, and does not need a 7B model in the
loop.

A pipeline here is a shell script under `/engram/user` plus the CLIs already
on `PATH`:

- `shomagent web` / `ask` / `stop` for a page or a document, one question
  at a time
- `quickyn` as a gate (`|| exit 0` to skip a run the model calls “no”)
- ordinary BusyBox for files, timestamps, and CSV
- `shomloop "<phrase>" /engram/user/<job>.sh` so cron, not the TTY, owns
  the schedule

The interactive UX (SINE, `:menu`, `:chat`) is how a person drafts and
approves that script. After `shomloop list` shows the row, the next run is
`crond` calling `shomloop run <id>`. Logs land in `/tmp/shomloop/<id>.log`
(`shomloop logs`). Container start runs `shomloop restore` and brings the
ledger back. The model is only invoked where the script asks.

That split is what makes a smaller device plausible:

| Constraint | What to use |
|------------|-------------|
| About 2 GB RAM | `SHOMSKY_MODEL=tiny` (Qwen2.5 0.5B, ~400 MB). `qwen1.5` and `gemma` are the next steps up if answers are too thin. 7B Q4 wants about 8 GB. |
| Weak tool calling | `ENGRAM_TOOL_STYLE=text`. Better: keep the cron job on shell and `shomagent` / `quickyn`, and do not ask the small model to emit tool JSON at all. |
| Slow CPU tokens | Draft the plan on a larger alias, then point cron at the script. Each cron tick should be one short `ask` or one `quickyn`, not a SINE session. The status line’s `tok/s` in SINE is the measurement. |
| Small context | Watch the `ctx` meter. Compactify in `:chat`. `shomagent talk` already clips history (last 12 messages) and excerpts (documents past 80,000 characters, streams past the last 200 lines). |
| No GPU | The flagship image is CPU-only musl. CUDA is a separate stub image, not the research default. |
| Untrusted side effects | Hallucination mode for replay. Agent mode inside the container, with the container as the trust boundary (`--read-only` rootfs, dropped capabilities, `allow_root_mode = false` when the study does not need the escape hatch). |

A concrete small-device loop, in the same shape as the headlines job:

```bash
#!/bin/sh
# /engram/user/notes_digest.sh
set -e
out=$(shomagent read /engram/user/notes.md)
id=$(printf '%s\n' "$out" | sed -n 's/.*shomagent#\([0-9][0-9]*\).*/\1/p' | tail -n 1)
test -n "$id"
set +e
quickyn "is there a new decision in this file?" /engram/user/notes.md
status=$?
set -e
# 0 = yes, 1 = no (skip), 2 = error
if [ "$status" -eq 2 ]; then exit 2; fi
if [ "$status" -ne 0 ]; then exit 0; fi
shomagent ask "$id" "one paragraph: what changed that I should remember?"
```

Register it once the script is boring and correct:

```bash
shomloop "daily at 5pm" /engram/user/notes_digest.sh
shomloop list
```

Open questions this platform is built to sit with, rather than to close:

- How small a local model can drive a useful `ask` when the page or file
  is already attached and the question is one sentence.
- Which intents are worth promoting with learn, and which should stay
  ephemeral shell.
- How often a novelty filter should speak on a machine that is also the
  researcher’s only terminal.
- What a pipeline looks like when the planner and the cron model are
  different aliases, or when cron uses no model except `quickyn`.

Further reading: [operator manual](../llm.txt), [models](models.md),
[shomagent](shomagent.md), [shomloop](shomloop.md),
[shomorchestrate](shomorchestrate.md), [SINE](sine.md),
[sine-usecase](sine-usecase.md), [learn](learn.md), [quickyn](quickyn.md).
