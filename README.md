# Shomsky Linux

Shomsky Linux is an Alpine-derived Linux distribution distributed as a Docker
container. Its linux shell is an LLM agent that can use real tools against the
filesystem, or run in safer modes that only simulate writes.

How to run it, including mounts and the in-shell verbs, is in [llm.txt](llm.txt).

## Quick start

Pull the published image from GitHub Container Registry:

```bash
docker pull ghcr.io/mtshomskyieee/shomsky-linux:latest
# or pin a release:  ghcr.io/mtshomskyieee/shomsky-linux:0.1.0
```

Run it (use `tiny` if you want a small model for a first smoke test):

```bash
mkdir -p engram/user .hallucination_shell_history
docker run -it --rm \
  -p 127.0.0.1:1337:1337 \
  -v shomsky-models:/engram/models \
  -v "$PWD/engram/user:/engram/user" \
  -v "$PWD/.hallucination_shell_history:/engram/.hallucination_shell_history" \
  -w /engram/user \
  -e SHOMSKY_HOST_UID="$(id -u)" -e SHOMSKY_HOST_GID="$(id -g)" \
  -e SHOMSKY_MODEL=tiny \
  ghcr.io/mtshomskyieee/shomsky-linux:latest
```

First run downloads a GGUF into the `shomsky-models` volume, starts
[mistral.rs](https://github.com/EricLBuehler/mistral.rs), then drops you into
`engram-shell`. Exit with `:exit` or Ctrl+D. `:emerge` pauses that
prompt and serves the rest of the session at <http://localhost:1337>
(Ctrl-C on this terminal returns).

Package page: https://github.com/mtshomskyieee/shomsky-linux/pkgs/container/shomsky-linux

### Your home directory under /engram is /engram/user
Agent-mode files start in `/engram/user`, bind-mounted to `./engram/user`
on the host (override with `SHOMSKY_USER_DIR`). The first
`./start-shomsky-linux-shell.sh` asks whether `SHOMSKY_USER_DIR` should be
your home directory or `./engram/user`; later starts reuse `.env`.
Run `./start-shomsky-linux-shell.sh reask` to choose again. The agent prompt then shows `[home]`
or `[engram]`. Hallucination
mode does not use that directory. Hallucination session JSON is
bind-mounted to `./.hallucination_shell_history` (override with
`SHOMSKY_HALLUC_HISTORY`).

#### Host permissions

`./engram/user` and `./.hallucination_shell_history` stay owned by **you** on
the host, so you can copy files in and edit what the shell creates. This holds
for rootless Docker and Podman (container root is your user), rootful Docker
(the launchers pass `SHOMSKY_HOST_UID`/`SHOMSKY_HOST_GID`; add the two `-e`
flags shown above to a bare `docker run`), and Docker Desktop. On every start
the entrypoint returns any stray files to that owner (`containers/owner.sh`).
Builds before 1.0.18 chowned these folders to the image's UID 1000. On rootless
hosts that shows up as an unknown owner such as `100999`, and the next start
of a current image repairs it.

### From this repo (Compose)

```bash
# optional: cp .env.example .env   # then set SHOMSKY_MODEL=tiny for low RAM
./start-shomsky-linux-shell.sh          # pick agent or hallucination mode
./start-shomsky-linux-shell.sh reask    # also choose the working directory again
# or: ./agent_sh.sh / ./halluc_sh.sh
# or: ./scripts/shell.sh
```

Use **`./agent_sh.sh`** / **`./scripts/shell.sh`**, not bare `up`. Those
launchers give a real TTY and commit apk installs onto a local
`shomskylinux:installed` image so packages survive the next start. Compose’s
attached helper menu (`w Enable Watch`) steals the keyboard, so you never get
an `engram-shell` prompt. `./start-shomsky-linux-shell.sh` wraps the launcher
and prompts for agent or hallucination mode. Tests still use
`docker compose run --rm`.

If you prefer `up`:

```bash
COMPOSE_MENU=false SHOMSKY_MODEL=tiny docker compose up --menu=false
```

## Modes

| Mode | Behavior |
|------|----------|
| `agent` (default) | LLM with real tools; shell-shaped lines hit BusyBox immediately; `cd` persists |
| `hallucination` | Guided virtual shell (builtins in-memory) + LLM fallback; no disk writes |
| `root` | Bypass the LLM; lines go straight to BusyBox ash with persistent cwd (config-gated) |

Switch at the prompt with `:mode agent|hallucination|root`.

`:emerge` hands the continuing session to a browser terminal on
`localhost:1337`. The container TTY waits until Ctrl-C. Launchers publish
that port on `127.0.0.1` only.

## quickyn

One-shot yes/no from the current local model, with a confidence score. Optional
file is chain-of-thought context before the question. Full reference:
[docs/quickyn.md](docs/quickyn.md).

```bash
quickyn "is paris in france?"
# yes 0.91

quickyn "ship this?" notes.md   # warns on stderr if file > 1000 chars
```

Stdout: `yes 0.91` or `no 0.42`. Exit: `0` = yes, `1` = no, `2` = error.
In agent mode the name runs as a direct shell command (not chat).

## shomagent

Background agents you can hold a conversation with. Long-running watches stay
off your TTY; they only interrupt when a novelty filter decides the finding is
new. Documents can be attached read-only or read/write and queried with `ask`.
Live pages can be opened with `web` and acted on by visible text (`click` /
`type`). Full reference: [docs/shomagent.md](docs/shomagent.md).

`shomagentd` starts with the container. Members are listed by id (`#1`, `#2`, …).
**You must create a member before `ask` / `talk` / `write` / `click` / `type`.**

### Command reference

| Command | Purpose |
|---------|---------|
| `shomagent` / `shomagent roster` | List members (`▶` running, `⏸` paused, `◇` read, `◆` readwrite, `◎` web) |
| `shomagent watch "<cmd>" --tell-me "…"` | Run a command; watch its stream for the brief |
| `shomagent spawn "<cmd>" …` | Same as `watch` |
| `shomagent read <path>` | Attach a **read-only** document member |
| `shomagent readwrite <path>` | Attach a **read/write** document member |
| `shomagent write <id> "<text>"` | Append text to a **readwrite** document |
| `shomagent write <id> --replace "<text>"` | Replace the whole file |
| `shomagent web <url>` | Attach a live headless-browser page |
| `shomagent web <url> --browser` | Same, but stay in the foreground until `quit` |
| `shomagent click <id> "<text>"` | Click a link or button by its visible text |
| `shomagent type <id> <label> <text>` | Type into a labeled field (does not submit) |
| `shomagent ask <id> "<question>"` | One-shot question (answer prints as `#N > …`) |
| `shomagent talk <id>` | Interactive chat (`:q` to leave) |
| `shomagent pause \| resume \| stop <id>` | Control a process member; `stop` on a doc detaches (file kept) |

Flags on `watch` / `spawn` / `read` / `readwrite` / `web`: `--name`, `--tell-me`.
`watch` / `spawn` also support `--persist` (writes `./shomagent_crew.d/<name>.toml`).

In `engram-shell`: `:shomagent` / `:agents` for roster peek.

### Example: ask a document

```bash
# 1) Attach a writable notes file (creates it if missing)
shomagent readwrite notes.md
# ⟡ shomagent#1 readwrite (…/notes.md)

# 2) Save facts into the file
shomagent write 1 "paris is in france"
shomagent write 1 "capital: paris"

# 3) Ask — the answer is the next line starting with #1 >
shomagent ask 1 "where is paris"
# #1 > …answer from the document…

# Read-only variant (cannot write):
shomagent read details.md
shomagent ask 2 "summarize the key points"
# shomagent write 2 "…"  → error (read-only)
```

### Example: browse Hacker News

Open a URL in headless Chromium, ask about the page, then follow a story by
clicking its title (use the exact link text from the page or from `ask`):

```bash
# 1) Attach the front page
shomagent web https://news.ycombinator.com
# ⟡ shomagent#1 web (https://news.ycombinator.com)

# 2) Ask what is on the page
shomagent ask 1 "what are the top story titles?"
# #1 > …titles from the page…

# 3) Open a story by clicking its visible title (or use the numbered list: click 3)
shomagent click 1 "Show HN: My cool project"
# clicked Show HN: My cool project

# 4) Ask about the article you landed on
shomagent ask 1 "summarize this page in two sentences"
# #1 > …

shomagent stop 1   # closes the browser

# Or stay in the foreground (page text on screen until quit):
# shomagent web https://news.ycombinator.com --browser
# web> what are the top stories?
# web> click 3
# web> quit
#
# Inside engram-shell, :web is the same idea: scroll to "Links and buttons",
# then chat> click N. New urls / clicks clear chat context automatically.
```

### Example: watch a process

```bash
shomagent watch "npm run dev" \
  --tell-me "when a request 500s, with the stack trace root cause"
# ⟡ shomagent#1 attached (pid …)

shomagent                 # roster
shomagent ask 1 "is it only orders?"
shomagent talk 1          # interactive; :q to leave

shomagent pause 1
shomagent resume 1
shomagent stop 1
```

Novel findings interrupt the shell between prompts (no log spam):

```text
⟡ shomagent#1 ─ 3 × 500 on POST /api/orders
  root cause: …
```

### Repo drop-ins

Ship watchers under `./shomagent_crew.d/*.toml` (overrides
`/etc/shomsky/shomagent_crew.d/` for the same `name`):

```toml
# ./shomagent_crew.d/dev-watch.toml
name = "dev-watch"
command = "npm"
args = ["run", "dev"]
tell_me = "when a request 500s, with the stack trace root cause"
restart = "on-failure"
autostart = false
```

Or: `shomagent watch "…" --name test-loop --tell-me "…" --persist`

## Models

Set `SHOMSKY_MODEL` to one of the aliases in `/etc/engram/models.toml`:

- `mistral` (default) — Mistral 7B Instruct v0.3 GGUF Q4_K_M
- `qwen` — Qwen2.5 7B Instruct GGUF Q4_K_M
- `deepseek` — DeepSeek distill GGUF
- `tiny` — Qwen2.5 0.5B Instruct GGUF (CI / smoke tests)

## Learn

Prefix a line with `,` or `??` to treat it as **intent**. The shell shows a
real shell plan, you confirm, it runs, then you can **save** it as a command
under `~/bin` (with man page + BATS). Promote only installs if the test
passes. Package for others with `shomsky publish <name>` (apk →
`/usr/local/bin`). Full reference: [docs/learn.md](docs/learn.md).

```text
$ , show the five largest files here as a table
  ⟡ plan:
      find . -type f -printf '%s\t%p\n' | sort -rn | head -5 | column -t
  [r]un / [e]dit / [q]uit?
```

## Skills

Markdown skills live under `/engram/skills`. Skills with `always_load: true`
are inlined into the system prompt; others are loaded on demand via the
`load_skill` tool. See [docs/engram.md](docs/engram.md).

## Test

```bash
docker compose run --rm tests          # shell + shomagent + quickyn + learn suites (no LLM)
docker compose run --rm tests-llm      # agent + hallucination LLM checks (tiny)
# or on the host against a built image:
./tests/run.sh
RUN_LLM_TESTS=1 ./tests/run.sh         # when mistralrs is already up
# crate-level unit tests:
#   cargo test -p shomagent -p shomsky -p quickyn
```

CPU-only: first start (model load + first tokens) can take several minutes.
See [tests/README.md](tests/README.md) and [docs/models.md](docs/models.md).

## Run

```bash
docker compose up
# first time / after code changes:
docker compose up --build
```

See [docs/build-and-publish.md](docs/build-and-publish.md) and
[docs/adr/0001-alpine-llm-linux-shell.md](docs/adr/0001-alpine-llm-linux-shell.md)
(Architecture Decision Records: [docs/adr/](docs/adr/)).

## License

Shomsky Linux original code is MIT, provided AS IS — use at your own risk
([ADR-0006](docs/adr/0006-mit-as-is-and-ai-contributions.md)). The container
is built from the [official Alpine Linux Docker image](https://github.com/alpinelinux/docker-alpine)
(MIT; Copyright (c) 2019 Natanael Copa — see
[third_party/docker-alpine/](third_party/docker-alpine/)) and aggregates Alpine
packages under their upstream licenses (including GPL-2.0 BusyBox). See
[LICENSE](LICENSE), [NOTICE](NOTICE), and [docs/licensing.md](docs/licensing.md).

Shomsky Linux is based on [Alpine Linux](https://alpinelinux.org/) and is not
affiliated with or endorsed by the Alpine Linux project.

AI-assisted contributors should load [docs/adr/](docs/adr/) and adhere to
Accepted ADRs before changing code (see ADR-0006).
