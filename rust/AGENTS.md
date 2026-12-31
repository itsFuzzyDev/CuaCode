# Working on the Rust half

The rules for `rust/`. [The guide at the root](../AGENTS.md) comes first, with the map of the repository, the platform facts and how to commit. [NOTES.md](NOTES.md) has the reason for most of what is here. [README.md](README.md) describes the screens.

| Crate | What it is | State |
| --- | --- | --- |
| `src/` | what every screen shares: the wire, the worker process, the chat as rows | shared |
| `term/` | what the terminal screens share: wrapping, markdown, colours, keys, pictures | shared |
| `clovi/` | the default screen, with rules in `clovi/AGENTS.md` that win over these | active |
| `quik/` | the compact terminal screen, with rules in `quik/AGENTS.md` | older |
| `fastrs/` | the terminal screen before quik | older |
| `app/` | the window, which builds a program called `cuacode` | parked |

## Commands

```sh
cargo check                      # does it compile
cargo test -p cuacode-clovi      # Clovi alone
cargo test --workspace           # everything but app
```

A bare `cargo test` tests only the shared crate. `app` is outside the workspace, because its GPUI stack would land in every test run, so it has a command of its own that takes minutes the first time:

```sh
cd app && CARGO_TARGET_DIR=../target cargo test
```

- Use `cargo check` while you edit. Build or test when the program is the point.
- Do not set `debug = 2` in `Cargo.toml`, for the workspace or for one crate. It made `target/` 38 GB. See [Build size](NOTES.md#build-size).
- To free disk space use `cargo clean --profile dev` or `--profile release`. Never `rm -rf target`.

## Boundaries

- The shared half draws nothing, and a screen owns no logic about the chat.
- A terminal screen does not link a UI framework, and the window does not link a terminal library.
- A fix that every terminal screen needs goes in `term/`.
- A new screen is a crate here with a `[[bin]]`. `build.sh`, `run.sh` and `install.ps1` find it.

## Rules

- **One definition for each thing.** What a row looks like, the list of commands and the list of keys each have one owner. `--print` and `--frame` go through the same code as the screen.
- **An absence is not a zero.** Counters are `Option`, because the worker leaves one out when it has nothing to report. Never default a missing number to 0.
- **Do not invent a number.** If the wire did not say how long something took, what it cost or whether it worked, say nothing about it.
- **Nothing on the screen unless it earns the line.** No list of shortcuts, no greeting, no banner. `/help` is the one door.
- **A menu writes text and the worker reads it.** `/name`, `$name` and a path go into the message, so the worker keeps the only command table. Pickers, `/help` and `/permissions` are the exceptions.
- **A list comes from whoever owns it.** Providers, models, permission modes and commands come from the worker. Do not keep a copy in Rust.
- **Nothing is offered that cannot be done.** A locked control says that it is locked.
- **A prompt waits for the keyboard to go still.** A permission or a question that arrives while somebody types is held until they stop.
- **A permission shows what is being allowed first,** then why it was stopped. All of the change can be reached by scrolling. Nothing is said after it is answered, because the call's own row is there. A question does keep its answer.
- **A permission has to be answered.** The worker waits for it with no time limit, so a screen that ignores one hangs.
- **Drawing does not touch the disk or the network.** Read on a thread or on the clock, never in a frame.
- **Mark a deliberate limit** with a `ponytail:` comment that names it and says how to lift it. `src/worker.rs` and `src/transcript.rs` have examples.

These have tests, and must keep them:

- Two answers never merge into one row. Streamed text carries the block it belongs to.
- The screen draws the person's own line, because the worker does not send it back during a live turn.
- `state` and `status` are different keys on the same envelope.
- `tool_calls` arrives in the provider's own dialect, and there are three.
- A row keeps the spaces it was given. Wrapping takes only the one space a break falls on.
- In fastrs, a new line lands at the caret, and the second fill of the `/` menu keeps the first.

## The fixture

`fixtures/replay.jsonl` is a recording of a real worker, and the tests hold the types to it. When `main.py`'s output changes, record it again and never edit it:

```sh
python3 fixtures/record.py ../main.py <session-id>
```

It has everything the chat has, so record only a chat with nothing personal in it. `fixtures/make_session.py` makes one.

## Traps

In a terminal:

- `\r` is Enter, and `0x0A` is ctrl+j. Which bytes shift+enter sends depends on the terminal, so ask with `./run.sh clovi --keys` before you change the binding. What a terminal claims to support is not evidence.
- A key sequence that crossterm cannot read is dropped. It must not end the program.
- On Windows the input mode belongs to the console and not to the process. Another program can change it, so a screen takes it back on every pass (`src/console.rs`).

In `app`, with GPUI:

- An element needs an `.id(...)` before `overflow_y_scroll`, `track_scroll` or a click handler, or the method is not found.
- A `TextRun` background has no padding and no corner, so inline code is an element of its own.
- A child of a scrolling column shrinks unless it has `.flex_shrink_0()`.
- `use gpui_kit::*` hides the built-in `#[test]`. Name what a test module needs instead.
- Do not add plain `gpui` beside `gpui-kit`. They do not resolve together.
- Hex colours are `#rrggbbaa`.
- A box is a state root and not a label. A path on this machine means nothing on another one.

[NOTES.md](NOTES.md#gpui) has the rest.

## One job per file

- `app/state.rs` - the state root, read. `projects.json` and
  `sessions/*/meta.json` as `handler/session/store.py` writes them, the
  session list grouped under its project, a transcript's tail, and the fold that
  turns records into the rows a person reads. Owns no drawing, and runs no
  worker: opening a process to hear it read a JSON file buys nothing but a
  process.
- `app/view.rs` - what the shell is made of: the chrome, the rail, the
  transcript's rows, and the composer. Draws, and owns no state.
- `app/theme.rs` - the palette and the numbers. Superset's `ember`, quoted from
  their own `globals.css` and `ember.ts`, opaque. Draws nothing.
- `app/motion.rs` - the hover clock, the pulse, and the arrival curve a menu
  rides. Reads the clock at paint time.
- `app/main.rs` - the window, the keys, the four composer menus, and the cache.
- `app/agent.rs` - one worker, on this machine or on a box, and the little that is
  live rather than on disk: busy, phase, error, a permission ask, and the listing a
  box's worker answers `session.list` with.
- `src/wire.rs` - the envelope and its fields. The format, and nothing else.
- `src/worker.rs` - find python and `main.py`, spawn, read lines, reap.
- `src/hosts.rs` - `~/.cuacode/hosts.json`: the boxes a worker can run on, how
  `ssh` is handed the worker, and the one command that reads a file out of a box's
  own state root.
- `src/session.rs` - the conversation's state, folded from events, plus sending.
- `src/cache.rs` - when a long chat's prompt is likely no longer cached, as the screen says it.
- `src/models.rs` - the list of models: the group each is in, what it can do, and the
  effort chosen with one.
- `src/setting.rs` - a provider, model, effort or permission mode chosen for one chat or for
  all of them: the command it sends, and the words beside a value only this chat has.
- `src/transcript.rs` - events folded into rows: the model a UI draws.
- `src/code.rs` - a fenced line read as the tones a terminal draws code in: what
  the fence's language says a comment is, and what the line before it left open. Both
  TUI frontends map its tones to their own palette; a second vocabulary in a frontend
  is how two panes end up disagreeing about what a comment looks like.
- `src/console.rs` - the console's input mode, kept the way a frontend needs it, and
  the filter that keeps a terminal sequence out of the message being typed. The mode
  belongs to the console, not to a process: anything else on that console can set it,
  and with `ENABLE_VIRTUAL_TERMINAL_INPUT` on, the pointer's moves arrive as
  characters and the keyboard's keys stop matching. `Claim` reasserts it every pass;
  `Typing` is the second door, for the sequence that got in anyway.
- `src/version.rs` - the build stamp `build.rs` gives it, and the one question
  about origin that answers "is this code out of date". Fetches, so it is asked
  on a thread and never from a frame.
- `src/doctor.rs` - `cuacode doctor`: the build, the tree, and how far behind it
  is; `--upgrade` is the same answer acted on: fetch the branch the remote names
  as its default, fast-forward onto it, then rebuild. It does not use the local
  branch's upstream, which a fork can leave pointing at the fork. Its tiny
  `cuacode-doctor` binary keeps Windows from having to overwrite a running
  frontend. Prints and exits, before any window is made.
- `src/steps.rs` - the rows as turns, with the work between two answers on one line, and
  the one table of words for what a call is doing and has done.
- `term/` - what the terminal frontends share and the shared half cannot hold, since it
  draws nothing: `text` (wrapping, links, columns), `markdown`, `call` (a call's name,
  its details, a permission's document), `ink` (the palette), `keys`, `ask`, `input`, and
  `launch` (the flags, and `--frame`). A fix there lands in every terminal frontend.
  `term/picture.rs` is every picture in a cell: how one is sent, the small ones with a
  message, and the large one. It is off unless the terminal is one known to draw them.
  `term/live.rs` is a picture that goes on changing, for the window the agent works in. A
  thread reads it, and only while it is on the screen.
- `quik/view.rs` - what a row looks like in cells.
- `quik/keys.rs` - every global key as a named action, and `~/.cuacode/keys.json`.
- `quik/main.rs`, `quik/menu.rs` - the window, the keys, and the `/`, `$`, `@` menus.
- `fastrs/view.rs` - what a row looks like on the page, in cells.
- `fastrs/menu.rs` - the `/`, `$` and `@` menus: the rows, the filter, and
  what choosing one writes onto the message. The calls list behind ctrl-o is the
  same menu with the conversation's own calls in it, so it is a picker: it opens
  apart from the line and chooses by opening a row rather than writing one.
- `fastrs/main.rs`, `app/main.rs` - keys, layout, wiring, the message being
  typed and its caret, and nothing else.
