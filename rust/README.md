# cuacode-rs

CuaCode's two screens, in Rust, over one worker, which is the Python process in the
parent directory. Clovi, in the terminal, is the one that new work goes into. The window
is parked. The shared part draws nothing, and no screen is built into it.

[AGENTS.md](AGENTS.md) has the rules and the commands, and [NOTES.md](NOTES.md) the
reasons behind them.

## Where things are

```
rust/
  src/wire.rs          the envelope and its events, as they cross
  src/worker.rs        find python, find main.py, spawn, stream, reap
  src/session.rs       the conversation's state, folded from events
  src/transcript.rs    the conversation as rows: the model a UI draws
  fixtures/            a recorded stream, and the script that records one
  tests/               the fixture and the fold, held against the types
  term/                drawing in a terminal: wrapping, markdown, colours, keys
  clovi/               the screen in the terminal, with rules in `clovi/AGENTS.md`
  app/                 the window: projects and sessions, the conversation, and
                       the composer (GPUI, superset's look), a program called `cuacode`
```

## Run them

```bash
./run.sh                 # Clovi, in the terminal
./run.sh cuacode         # the window
./build.sh clovi         # just build one
./rust/app/app.sh        # the window as a real macOS bundle
```

On Windows, `cuacode` runs `run.cmd`, which starts the Clovi that `install.ps1` built. The
program finds `main.py` by walking up from where it is run, and `CUACODE_WORKER` names
another one.

Clovi takes `--home <dir>`, to run against a throwaway state root, and `--fixture <file>`, to
replay a recorded stream with no worker, no model and no network. With a fixture, `--print`
prints the conversation as text and `--frame 100x40` prints one frame, which are the ways to
see what it draws without a terminal. `--keys` prints the bytes a terminal sends for a key.

A launch can carry the message to open with. `cuacode clovi fix the parser` starts a chat and
sends those words once the worker is up, and one argument that names a file is that file's
contents.

## The path an event takes

One line of stdout becomes a row on the screen in four steps, each in its own
file because each answers a different question:

```
stdout line ->  wire::parse        what did the worker say?
                session::apply     what is true of the conversation now?
                transcript::apply  what does the conversation hold?
                view::pieces       what does that row look like?
```

A frontend that wants to draw something else replaces the last step and nothing
before it. `--print` replaces that step too, which is why it cannot drift from
what the terminal shows.

## The fixture is the point

`fixtures/replay.jsonl` is one session's entire replay as real stdout, recorded by
`fixtures/record.py` against a throwaway `CUACODE_HOME` seeded with a copy of that
session (blobs included, because `session.load` calls `messages()`, which rehydrates
images). It is what lets a frontend be built and tested with no worker, no model, no
network and no API key.

It is committed, so what it is recorded *from* matters: use a session with nothing
personal in it. The one here is synthetic (`fixtures/make_session.py`, a made-up
project under `/Users/someone`), because the recording copies a session's content out
verbatim, secrets and paths included, and hand-editing it afterwards proves nothing.

```bash
python3 fixtures/record.py ../main.py <session-id>   # record a stream
cargo test --workspace                               # hold the types to it
rust/target/release/clovi --print --fixture fixtures/replay.jsonl
```

`--workspace` does not reach the window app, which is outside the workspace.
[AGENTS.md](AGENTS.md) has its command, and the traps. It is worth the two minutes
before the first change.

## The app

`cuacode` (crate `cuacode-app`, `rust/app/`) is the app this tree is built
towards: one window, several projects, and the sessions standing in each.

```text
+------------+-------------------------------------+-------------+
| rail       |  top bar                            |             |
|  sessions  +-------------------------------------+  session    |
|  projects  |  the conversation                   |             |
|  sessions  +-------------------------------------+  plan       |
|  footer    |  the composer                       |             |
+------------+-------------------------------------+-------------+
```

**The rail** is the product: `Sessions`, then a heading per promoted project with
its sessions under it, then `No directory` for the sessions whose directory was
never promoted. A project folds; the row the pointer is on lights up; the
selected one wears a wash of the foreground.

**The conversation** is read out of the session's own record and folded, which is
the difference between a transcript and a log. Between one answer and the next,
every call and its result is **one row**: `5 calls · read, edit`, which opens on a
press to show each step and what it answered. A failing step is marked. The
model's reasoning is the run's own note, and it does not stack.

**The composer** is one card at the foot of the column, and it is where the next
run is decided:

| chip | what it sets | when |
|---|---|---|
| project | where the session stands | only until the session has started |
| provider | which account answers | always |
| model | which model on that account | always |
| permissions | `ask`, `auto`, `bypass`, `yolo` | always |

The location chip locks the moment a session is selected, and wears a lock rather
than a chevron so it reads as settled instead of broken. That is the worker's own
rule: it only takes a `cwd` before the first record.

**Where it reads.** Nothing is driven over IPC for the shell itself. The window
reads the state root directly, exactly as `handler/session/store.py` writes it:
`projects.json`, `sessions/*/meta.json`, a session's `messages.jsonl` (from the
end), its `todo.json`, and `config.json`. Plus two questions only the machine can
answer, each asked once and never in a frame: `git -C <dir>` for the changed
files, and the worker's own provider registry through one `python3 -c` at boot.
The worker is driven for liveness only (`agent.rs`): busy/stop, errors, and
permission asks. The disk stays the transcript.

**On a box.** A machine from `~/.cuacode/hosts.json` is a state root this window
cannot open: its folders are on that machine. So a box is what the screen is a
view of, and changing the machine swaps all of it - selection, cache, transcript,
and the rail, which becomes that worker's own `session.list` grouped under each
session's directory (that box's `projects.json` is not read). The location chip
then names the directory that box's entry put the worker in, and is locked:
every other path the chips know is a path on this machine and names nothing over
there. Choosing a machine is stated as a new conversation by the picker itself,
and that is what it now does.

A conversation over there is still drawn from a transcript on a disk, so it is
fetched: the tail of that box's `messages.jsonl`, through
`Host::read_command` and `worker::ssh_argv_for`, on the same thread pair `git`
and the catalogs use, one read per change of that box's `meta.json`. The plan
panel has no such reader and draws nothing on a box, which is the honest way to
say it was not read.

**Why it is fast.** The render path does not touch the disk. Files are read on a
clock keyed on a `(length, mtime)` stamp, the transcript is read from **the end**
(the last 256KB, with the partial line it landed in dropped), the fold runs once
per read rather than per frame, and the clock naps at 33ms while something is
moving and 250ms when nothing is. The first pass read the transcript inside
`render`, and on a 2.8MB session that was 10.6ms of parsing per frame, 0.32s of
CPU for every second of hovering.

**Where the look comes from.** Superset's (`https://superset.sh`, ELv2), read out
of their own source rather than eyeballed off screenshots: `ember.ts` for the
palette, `globals.css` for the washes, their `PromptInput` for the composer, and
their rail and sidebar for the two columns.

Their dark theme is warm, and that is the whole character of it: a brown-black
`#151110`, greys that lean warm, a warm off-white `#eae8e6` that is never white,
and one hot orange `#e07850` for what you can act on. Two of their rules are kept
exactly: a row is marked by a low-opacity wash of the **foreground**, so a lit row
tracks its own text; and the accent means "you can act on this" and nothing else.

One place this window departs from theirs: **nothing here is translucent.** Their
window is a vibrancy material with translucent planes over it. This one is a
page, and every surface is opaque, for two reasons: `--background` there is an
opaque `#151110` and a translucent one over a bright desktop is not that colour,
and `theme.rs` can then check every tone against a contrast target instead of
against a wallpaper. Those checks are tests, not comments.

The dependency is one line:

```toml
gpui-kit = "0.7.0"
```

`gpui-kit` is a facade that pins and re-exports the matching `gpui-pre` release,
`gpui-base` and `gpui-component`. Two things worth knowing before touching it:

- `gpui` on crates.io (0.2.2) is a different, older line from the `gpui-pre`
  snapshots the component library builds against: `gpui-component` 0.7.0 pins
  `gpui-pre =0.3.7` exactly. Mixing the two fails to resolve.
- All of it is Apache-2.0. The GPL that makes Zed's UI crates dangerous to copy
  is in Zed's own crates, not in the framework or in these components.

The alternative is writing the text field by hand: GPUI ships no single-line
input, and its own `examples/input.rs` is 784 lines of it (IME, UTF-16 selection,
shaped lines, clipboard). The component library exists to spare that.

**Files.** `state.rs` reads the root and owns no drawing; `view.rs` draws and owns
no state; `theme.rs` is the palette and the numbers, with the contrast checks as
tests; `motion.rs` is the hover clock and the pulse; `main.rs` is the window, the
keys, the four composer menus and the cache; `agent.rs` drives one worker, on this
machine or on a box, and keeps the listing a box's worker answers with.
`app.sh` builds it as a real macOS bundle into `~/Applications`.

## Not done

- the app's conversation has no syntax highlighting in its code spans, and its
  model chip is display-only: a picker it has no list for would be pretending
- the rail renames a session (the worker's `session.rename`), but has no delete
  affordance and does not rename, re-icon or pin a project: those are the
  worker's verbs and the rail only reads them
- the app's field is single-line on purpose; mid-turn its send circle is the
  Stop, and sends the same `cancel` a terminal's escape sends
- the sidebar's `Files` tab is a placeholder, and a diff is drawn from its first
  400 lines
