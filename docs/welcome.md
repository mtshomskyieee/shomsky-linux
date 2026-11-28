# Welcome to Shomsky Linux

## Contents

- [1. What Shomsky Linux is](#1-what-shomsky-linux-is)
- [2. How Shomsky Linux enables AI researchers](#2-how-shomsky-linux-enables-ai-researchers)
- [3. Example: a lab notebook on a schedule](#3-example-a-lab-notebook-on-a-schedule)
  - [Start with a small model](#start-with-a-small-model)
  - [Attach a notes file and ask](#attach-a-notes-file-and-ask)
  - [Gate with quickyn](#gate-with-quickyn)
  - [Save a daily job](#save-a-daily-job)
- [4. Conclusion and invitation](#4-conclusion-and-invitation)

A short path for new users. For the deeper lab orientation, see
[writeup.md](writeup.md). For the catalog of research scenarios, see
[use-cases.md](use-cases.md).

## 1. What Shomsky Linux is

Shomsky Linux is an Alpine-derived container whose linux shell is a local
language model. The model runs on your machine. Next to it sit ordinary
programs — `shomagent`, `quickyn`, `shomloop`, learn, and SINE — that both you
and the model can call from the command line.

Weights are not baked into the image. On first start, a GGUF downloads into a
Docker volume and mistral.rs serves it locally. The container is the sandbox:
agent mode can run real tools inside it; hallucination mode keeps a virtual
filesystem when a study must not write the disk.

The flagship image is CPU-only. It is meant to run on a small laptop with no
GPU. Start with `SHOMSKY_MODEL=tiny` (~400 MB, about 2 GB RAM). Step up to
`qwen1.5` or `gemma` if answers are too thin. A 7B model wants about 8 GB.
See [models.md](models.md).

## 2. How Shomsky Linux enables AI researchers

The platform is a bench for studying a local model plus a real shell:

- **Local inference.** No hosted API in the critical path. After the GGUF is
  on disk, chat and tools can run offline.
- **A shell that still acts like a shell.** `ls` and pipelines run in BusyBox
  without waiting on the model. Natural language goes to the GGUF.
- **Agents aimed at one thing.** `shomagent` attaches a process, a document,
  or a live page. `ask` and `talk` stay scoped to that member. Findings only
  interrupt when a novelty filter decides they are new.
- **Schedules that outlive the prompt.** `shomloop` turns a phrase like
  `daily at 5pm` into cron. Job scripts live under `/engram/user`.
- **Plan, then approve.** SINE shows a plan before tools run. Cron should
  call a narrow script afterward — one short `ask` or one `quickyn` — not an
  open planner session.
- **Safe replay.** Hallucination mode is the path when the study is the
  dialogue and must not touch the real disk.

The use-case catalog in [use-cases.md](use-cases.md) lists what runs today and
what a researcher can compose from those same tools. [writeup.md](writeup.md)
explains the ingredients, the UX, and why pipelines on a small device look
like a shell script plus a small model.

## 3. Example: a lab notebook on a schedule

This walk uses tools that already ship. It is the light notes loop, not the
Hacker News browser job. For the browser variant later, see
[sine-usecase.md](sine-usecase.md).

### Start with a small model

From a checkout, pick `tiny` and start the shell (full mounts and flags are in
[writeup.md](writeup.md)):

```bash
./choose_llm.sh          # pick tiny
./start-shomsky-linux-shell.sh
```

Or pull the published image and run with `SHOMSKY_MODEL=tiny` and
`ENGRAM_TOOL_STYLE=text` as in that same writeup. The first CPU model load and
the first completion can take several minutes. The shell prompt is the signal
that inference is up. Working files live under `/engram/user`.

### Attach a notes file and ask

```bash
shomagent readwrite notes.md
# ⟡ shomagent#1 readwrite (…/notes.md)

shomagent write 1 "the bench is /engram/user"
shomagent write 1 "today: try a daily digest of this file"

shomagent ask 1 "where is the bench?"
# #1 > …answer from the document…
```

You should see a member id on attach (`⟡ shomagent#1 …`) and an answer line
that starts with `#1 >`. That is the whole interactive loop: one file, one
short question.

### Gate with quickyn

```bash
quickyn "is there a new decision in this file?" notes.md
# yes 0.71   → exit 0
# no 0.40    → exit 1
```

Exit `2` means error. A script can branch on that without opening a chat.

### Save a daily job

Write `/engram/user/notes_digest.sh` (same shape as in [writeup.md](writeup.md)):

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

Then:

```bash
chmod +x /engram/user/notes_digest.sh
/engram/user/notes_digest.sh
shomloop "daily at 5pm" /engram/user/notes_digest.sh
shomloop list
```

`shomloop list` should show the enabled row. Later runs are cron calling that
script; logs are `shomloop logs`. The model is only invoked where the script
asks — a `quickyn` gate and, on yes, one `ask`.

Type `:menu` any time for the map of modes, agents, loops, and system verbs.

## 4. Conclusion and invitation

Shomsky Linux is a way to try a small local model next to a real shell on the
laptop you already have. The interesting unit of work is often a short script:
attach a file or a page, ask one question, maybe gate with `quickyn`, and let
`shomloop` own the schedule.

Pull the image or start from this repo, open the shell, and type `:menu`:

```bash
docker pull ghcr.io/mtshomskyieee/shomsky-linux:latest
# or, from a checkout:
./start-shomsky-linux-shell.sh
```

Operator detail (mounts, verbs, requirements): [llm.txt](../llm.txt). Model
aliases and RAM guidance: [models.md](models.md). More scenarios:
[use-cases.md](use-cases.md). Deeper orientation: [writeup.md](writeup.md).
