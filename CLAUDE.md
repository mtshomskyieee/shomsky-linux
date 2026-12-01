# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Read the ADRs first

`docs/adr/` holds normative Architecture Decision Records. ADR-0006 requires AI-assisted changes to load `docs/adr/README.md` and every Accepted ADR relevant to the change, and to follow them. If a change knowingly violates an Accepted ADR, the superseding ADR (or Status change) must land in the **same** change set. How-to docs (`docs/*.md`) cover operations; ADRs cover the *why*.

## Project

Shomsky Linux is an Alpine/musl Docker distribution whose login shell, `engram-shell` (Rust), is an LLM agent. It talks to a local [mistral.rs](https://github.com/EricLBuehler/mistral.rs) OpenAI-compatible server on `127.0.0.1:1234`. GGUF weights are downloaded on first run into the `/engram/models` volume; the image itself stays small. The **container is the sandbox**.

## Commands

```bash
# Build the full image (compiles mistral.rs too: slow, RAM-heavy; lower CARGO_BUILD_JOBS on small hosts)
./scripts/build.sh                     # -> shomskylinux:dev + :latest

# Fast rebuild of the Rust binaries only (needs a prebuilt containers/prebuilt/mistralrs)
docker build -f containers/Dockerfile.shell -t shomskylinux:dev .

# Tests: the bash harness is the primary gate (what CI runs)
docker compose run --rm tests          # non-LLM suite: --self-test + tests/cases/*.sh
docker compose run --rm tests-llm      # tiny-model agent + hallucination checks (slow on CPU)
./tests/run.sh                         # on host against $IMAGE (default shomskylinux:dev)
RUN_LLM_TESTS=1 TEST_DRIVER=local ./tests/run.sh   # with mistralrs already up

# Rust unit tests (co-located #[cfg(test)])
cargo test -p engram-shell             # or -p shomagent / shomsky / quickyn / shomloop / shomorchestrate / engram-cmdfreq
cargo test -p shomagent novelty        # single test / filter by name

# TUI golden snapshots (ADR-0017) — accept intentional UI changes, then review the diff
UPDATE_SNAPSHOTS=1 cargo test -p engram-shell snapshot
# Render every snapshot frame to PNG for visual review (Read the PNGs)
cargo run --manifest-path tools/tuisnap/Cargo.toml -- target/tui-snapshots /tmp/tui-png

# Run interactively (use these, not bare `docker compose up`: Compose's menu steals the keyboard)
./start-shomsky-linux-shell.sh         # prompts agent vs hallucination; `reask` re-picks workdir
./agent_sh.sh | ./halluc_sh.sh | ./scripts/shell.sh

# Version bump (required on every PR to main)
./scripts/set-version.sh               # or ./scripts/set-next-version.sh
./scripts/check-version-bump.sh        # what CI enforces
```

The `tests` Compose service bind-mounts `./tests` read-only, so edits to bash cases apply without rebuilding the image. Changes to Rust code require a rebuild.

## Versioning (ADR-0010, CI-enforced)

`VERSION` (`MAJOR.MINOR.PATCH`) is the distro build number. It is independent of crate versions. Every PR to `main` must make it strictly greater than `main`'s value, and `rootfs/etc/os-release` (`VERSION_ID`, `PRETTY_NAME="Shomsky Linux X.Y.Z"`) must match in the same change. Use `set-version.sh` so both stay in lockstep. `engram-shell` compiles `VERSION` in via `include_str!`.

## Architecture

**Runtime processes** (`containers/entrypoint.sh` is PID 1): resolve `SHOMSKY_MODEL` against `/etc/engram/models.toml` → download the GGUF → start `mistralrs serve` → start `shomagentd` → `exec engram-shell`.

**Workspace** (root `Cargo.toml`):
- root package `engram-shell` (`src/`): the REPL/shell
- `crates/engram-cmdfreq`: reference stdio MCP server plus the command-frequency JSON store. The completer and `:top` read the store file directly, not over MCP.
- `crates/shomagent`: `shomagentd` daemon (background "crew" members that watch processes, documents, or headless-browser pages; ring buffers plus a novelty filter; unix socket under `/run/shomagent/`) and the `shomagent` CLI
- `crates/shomsky`: learn registry and `shomsky publish` (learned commands → local apk)
- `crates/quickyn`: one-shot yes/no + confidence CLI (exit 0 = yes, 1 = no, 2 = error)
- `crates/shomloop`: scheduled commands / crontab restore
- `crates/shomsky-avatar`: avatar text art (decode / fit / mono, image-free) + `convert` feature (PNG/JPEG → half-block art, cutout/card, scoring) + the `shomsky-avatar` importer CLI. The shell depends on it with `default-features = false` and must never link the image decoder (ADR-0018); Dockerfiles build it in a separate `cargo build`.
- `crates/shomorchestrate`: synchronous agent pipelines (`shomorc`; drop-ins in `rootfs/etc/shomsky/shomorc.d/`)
- `tools/img2ascii`, `tools/tuisnap`: excluded from the workspace. img2ascii holds only the hand-tuned preset hints (`JOBS`) on top of `shomsky-avatar`; preset output must stay byte-identical when shared conversion code changes. tuisnap renders snapshot frames to PNG.

**engram-shell flow:** `main.rs` (clap; `--once`, `--script`, `--self-test`) → `repl.rs` is the hub. It dispatches `:meta` commands in `handle_meta` (`:mode`, `:tools`, `:sine`, `:web`, `:emerge`, `:shomagent`, …), and routes each line by mode:
- `agent`: shell-shaped lines (`tools/shell_detect.rs`) run directly in BusyBox with a persistent `cd`. Everything else goes to the LLM (`llm.rs`), which uses tools from `tools/` plus MCP tools.
- `hallucination`: builtins run against an in-memory virtual FS (`halluc_fs.rs`, sessions in `halluc_session.rs`) and unknown commands fall back to the LLM. There are **no real disk writes**, and real/MCP tools are quiet no-ops.
- `root`: lines go straight to BusyBox ash. This mode is config-gated by `allow_root_mode`.
- A line prefixed with `,` or `??` is a learn intent (`learn/`): plan → confirm → run → promote to `~/bin` with a man page and a BATS test. Promotion only happens if the test passes.

**Hard invariants:**
- The shell executes tools and enforces mode policy, never the model server. Unknown tool names are ignored.
- Tool-call discovery has three styles: `native` (OpenAI `tool_calls`), `text` (regex-parsed from the reply, in `tools/text_parse.rs`, for small models), and `auto`. New tools must work under both `native` and `text`.
- MCP (ADR-0004): **stdio child processes only**, configured via `[[mcp_servers]]` in `engram.toml`. There is no `url` field, commands containing `://` are refused, and Compose must never publish MCP ports. Tools are exposed as `mcp__{server}__{tool}`.
- Must build on Alpine/musl with distro `rust`/`cargo` (edition 2021, `rust-version = 1.74`). Release profile is size-optimized (LTO, `opt-level = "z"`), so be careful about dependency bloat.
- Errors: `anyhow` for application paths, `thiserror` only at crate boundaries. Do not add another error framework.
- `src/` embeds assets via `include_str!` (`assets/emerge/*`, `assets/sine_image.txt`, `assets/brand/*.txt`). New embedded assets must also be `COPY`'d in both `containers/Dockerfile` and `containers/Dockerfile.shell`.

**Host bind-mount ownership:** the container runs as root, with no `USER` line. `/engram/user` and the hallucination history are host folders, so the entrypoint hands their files to the host owner through `containers/owner.sh`: `0:0` under rootless Docker/Podman (detected from `/proc/self/uid_map`), and `SHOMSKY_HOST_UID/GID` (or the mount's owner) under rootful Docker. Never `chown` bind mounts to the image's `shomsky` UID; on rootless hosts it becomes a subuid like 100999 and locks the user out. Covered by `tests/cases/workdir_owner.sh`.

**Filesystem contract inside the image:** `/engram/user` (agent working tree, bind-mounted from `./engram/user` or `SHOMSKY_USER_DIR`), `/engram/skills/*.md` (markdown skills with YAML frontmatter; `always_load: true` inlines them into the system prompt, the rest load via the `load_skill` tool; sources in `engram/skills/`), `/etc/engram/{engram,models}.toml`, and `/etc/shomsky/*`. `rootfs/` is overlaid onto `/` at image build.

## TUI work (ADR-0017)

Canvas screens (`menu`, `split_frame`/SINE, `sine_editor`, `edit_picker`) expose a pure `render(state, rows, cols) -> Canvas`, and their `draw()` wrapper is the only code that touches the terminal. Key handling goes through the shared `split_frame::Key`/`decode_key` and `handle_key(&mut state, Key)`. Snapshot tests call `tui_snap::pin(theme, avatar)` so colours are deterministic. Each run also writes `target/tui-snapshots/*.ansi`, and `tools/tuisnap` turns those into PNGs. Look at the PNGs for any visual change, because text diffs miss colour and avatar problems. `:chat`, `:quickyn` and `:web` still emit raw ANSI and have no snapshots.

## Testing conventions (ADR-0005)

- Default CI (`.github/workflows/ci.yml`) runs the VERSION bump check, `cargo test --workspace --locked` (with the TUI snapshots), `./scripts/build.sh`, and `docker compose run --rm tests`. It must stay green **without an LLM**. LLM smoke only runs when repo var `RUN_LLM_SMOKE=1`.
- Behavior that can be checked without tokens belongs in non-LLM `tests/cases/*.sh` (helpers in `tests/lib.sh`; stub-LLM suites in `tests/helpers/*_full.sh`) or in `engram-shell --self-test`.
- The hallucination golden path (`tests/cases/llm_hallucination_golden.sh`) is fixed: `ls -a` → `echo hi > hi.txt` → `ls -a` → `cat hi.txt` must yield exactly `""`, `""`, `hi.txt`, `hi`, ASCII-only, 3×. Don't loosen it.
- Use `SHOMSKY_MODEL=tiny` and `ENGRAM_TOOL_STYLE=text` for LLM automation.
- Releases are tag-driven only (`v*` → GHCR via `release.yml`). Never publish from PR builds.
