# Agent guide

Instructions for coding agents that change this repository. If you are only installing CuaCode, read [setup.md](setup.md) instead.

## What this repository is

CuaCode is an AI agent that uses a computer. It has two halves:

- **The worker** is Python, at the root. It is the agent: it talks to the model, runs the tools and keeps the chat.
- **The screens** are Rust, under `rust/`. Each starts a worker and talks to it in JSON lines over stdin and stdout. [WIRE.md](WIRE.md) is that protocol.

Clovi (`rust/clovi`) is the screen in the terminal, and new work goes there. `rust/app` is a window that is parked. Do not add features to it. Fix it only when a change to the shared code breaks it.

Prefer deleting code to adding it. Use what is here before you add a dependency or an abstraction. Keep changes in small, tested slices.

## Where things live

- `main.py`: starts the worker.
- `handler/`: the worker. `worker.py` holds the chat and its turn, `commands.py` is every command on the wire, `config.py` is the settings and `schedule.py` is the scheduler.
- `handler/agent/`: the agent loop. `main.py` is the rounds, `providers/` has one file for each kind of API, and `compact.py` does compaction.
- `handler/session/`: how chats and projects are kept on disk.
- `tools/<name>/`: one folder for each tool, with `Description.md`, `InputSchema.json` and `main.py`. Nothing to register. `tools/_safety/` decides which calls are risky.
- `integrations/`: skills, subagents, workflows, MCP servers and memory that ship with CuaCode.
- `system_prompt.txt`: the system prompt.
- `native/mac/`: the Swift helper that uses apps on a Mac. `native/mac/voice/` listens for speech.
- `rust/src/`: what both screens share. `rust/term/`: drawing in a terminal, for Clovi.
- `rust/clovi/`: Clovi, with its own rules in `rust/clovi/AGENTS.md`.
- `tests/`: the worker's tests. `rust/fixtures/`: recorded wire streams, and word lists that both halves test against.
- `scripts/`: checks that drive a real worker, and a cost report.
- `run.sh`, `build.sh`, `install.sh`: start, build and install. On Windows they are `run.cmd` and `install.ps1`, and `bin/cuacode.cmd` only starts `run.cmd`.
- `README.md`, `setup.md`, `setup/`, `SCHEDULES.md`: for people.

`docs/` is ignored by git. It has the maintainer's own notes, so do not put documentation there.

## Before you touch `rust/`

Read `rust/AGENTS.md`. For Clovi, also read `rust/clovi/AGENTS.md`, which wins where the two disagree. `rust/NOTES.md` has the reasons, so look there before you undo something that looks odd.

## Commands to run

Each test file for the worker is a script. Run the ones your change touches, then all of them:

```sh
python3 tests/test_goal.py
for t in tests/test_*.py; do python3 "$t" >/dev/null 2>&1 && echo "ok   $t" || echo "FAIL $t"; done
```

Use `venv/bin/python3` if the checkout has a `venv`. `tests/test_children.py` starts real workers and takes a few minutes by itself. The rest take about a minute together.

For the Rust half:

```sh
cd rust
cargo test --workspace
```

That does not reach `rust/app`, which is outside the workspace. `rust/AGENTS.md` has its command.

To see a screen without a terminal:

```sh
./run.sh clovi --frame 100x40 --fixture rust/fixtures/replay.jsonl
```

Do not start a screen from an agent shell in any other way. It needs a real terminal with a person at it.

## Things that catch agents out

- **State.** Everything that runs writes to `~/.cuacode`, which has the maintainer's real chats and keys. Set `CUACODE_HOME` to a scratch folder for anything you try by hand. The tests do this themselves.
- **The wrong worker.** `CUACODE_WORKER` is inherited from the shell, so you can drive another checkout without knowing. `run.sh` warns about it. Read the warning.
- **Build output.** `rust/target/` is gigabytes. Do not search it. `cargo clean --profile dev` gets the room back. Never delete it by hand, because a running screen may be in it.
- **Frontends are found, not listed.** `build.sh`, `run.sh` and `install.ps1` read the `[[bin]]` targets of the crates under `rust/`. The exceptions are `run.cmd` and `rust/src/doctor.rs`, which name them.
- **Old installs.** People update from any version, with the old `cuacode doctor --upgrade` or a `git pull`. When you remove or rename a program or a command, the old name has to lead to the new one. `tests/test_moved.py` does this for `quik` and `fastrs`.
- **`bin/cuacode.cmd` does not change.** `cmd.exe` reads a batch file by position while it runs, and an update replaces that file under it. Change `run.cmd` instead.

## Platform facts

- Using apps in the background is for macOS 14 or later. Speech needs macOS 26 or later. On Windows and Linux the agent uses the real pointer.
- Only Linux has a scheduler service. There is no launchd or Windows service.
- `rust/app` is not built on Windows.
- There is no CI and there are no release binaries. Do not claim that something works on a system you did not run it on.

## Rules for changes

- **Permissions fail closed.** If a check errors or gives no answer, the person is asked. A change to `tools/_safety/` or the permission modes needs a test that fails without it.
- **The wire is a contract.** Change `WIRE.md` with the code. Change what both halves match on, such as the words in `rust/fixtures/*.json`, on both sides at once.
- **Never edit a recorded fixture by hand.** `rust/fixtures/record.py` makes `replay.jsonl`.
- **Keep secrets and personal data out.** No keys, tokens or real chats in the repository, in logs or in test data.
- **New behavior needs a test** that fails without it. Run the full suite before you say that it works.
- **Keep the docs in step.** When a command, flag, mode or file changes, check `README.md`, `setup.md` and its pages, `SCHEDULES.md`, `WIRE.md` and `integrations/skills/`, which the agent itself reads. [setup/agent.md](setup/agent.md) must only name commands that exist.
- **Write plain English** in docs, comments and anything on the screen. Short sentences, active voice, no em dashes or curly quotes, no promotional words. Say what is true now. How it got that way belongs in the commit.

## Commits

Each subject has the form `type(scope): summary`, for example `fix(worker): keep a queued message through a compaction`.

- Types: `feat` for new behavior, `fix` for broken behavior, `docs` for documentation only, `test` for tests only, `refactor` for code that behaves the same, `perf` for speed, `ci` for workflows, and `chore` for everything else. Do not invent other types.
- Scopes: `worker`, `tools`, `providers`, `integrations`, `schedule`, `wire`, `clovi`, `term`, `rust` for `rust/src`, `app`, `mac`, `voice`, `windows`, `linux`, `install`, `docs`. Use the one that holds most of the change.
- Write the summary in the imperative mood, in plain English, with no period. Keep file and function names out of it.
- One behavior in each commit. A small change gets at most 2 commits. A large one that spans several areas gets at most 4. Put a fix to a commit that is not merged yet into that commit.
- Do not commit working notes, plans or reports.
- Add a body only when the subject cannot say why. Use two or three sentences: what it did before, then what it does now.
- Add a line that starts with `Tested:` and lists the checks that passed for this commit. If you did not run one, name it and say why. Co-author lines go after it.

## Branches and pull requests

- Leave commits, pushes, tags and releases to the maintainer unless the task asks for them.
- Work on a branch, and keep one subject in each pull request.
- Squash a pull request when it is one change, and rebase it when its commits are worth keeping. Merge commits are turned off.
- **Never force-push or rewrite `main`.** Installed copies update by moving forward along it, so a rewrite stops every one of them from updating.
