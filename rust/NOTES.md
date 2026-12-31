# Why the Rust half is the way it is

The reasons behind the rules in [AGENTS.md](AGENTS.md), and what each one cost to learn. You do not need this to make a change. Read the section for the part you are about to change, or before you undo something that looks odd.

- [Build size](#build-size)
- [Menus, prompts and permissions](#menus-prompts-and-permissions)
- [Enter and the newline key](#enter-and-the-newline-key)
- [The Windows console](#the-windows-console)
- [The window app](#the-window-app)
- [GPUI](#gpui)

## Build size

The size is held down at the source by `[profile.dev] debug =
"line-tables-only"` in `Cargo.toml`. Cargo's default is `debug = 2`, full DWARF
on every dependency, and that is what put this tree at 38GB: the debuginfo is
~90% of an `rlib` and nothing here ever points a debugger at one. A panic
backtrace keeps its file:line under line tables, which is the only thing that
was being read. Do not put `debug = 2` back, and do not add a per-crate
override for it -- the one workspace setting covers every frontend, including
the ones not written yet.

When the disk does still need the room back, delete the profile, not the
cache: `cargo clean --profile dev` drops `target/debug`, `cargo clean --profile
release` drops `target/release`; the next build relinks from crates.io, which
costs minutes once. Never delete `target/` while a frontend is running from it,
and never `rm -rf` it -- `cargo clean` is what knows which profile owns which
file.

## Menus, prompts and permissions

- **A menu writes text; it does not send a command.** `/name`, `$name` and a
  path are put on the message and the worker parses the finished line, so the
  command table and the skill list keep one owner each. A frontend dispatching
  its own actions would be carrying a second copy of both. Three things are the
  frontend's own and are the exceptions, all documented where they live: a
  picker (`provider`, `model`, `permissions`, a session) switches rather than
  writes, and `/help` and `/permissions` typed whole are read in the screen's own send
  path, because the worker has no command for either and the alternative is
  prose about keys going to the model.
- **A prompt waits for the keyboard to go still.** `main.rs`'s `raise_ask` is the
  only place a permission or a question becomes the panel: an envelope that arrives
  while someone is typing is held, not drawn, and goes up once the last key is
  `ASK_AFTER` old. The worker is blocked on the answer either way, so the wait costs
  nothing but the wait, and the field keeps working while it waits, so the message
  being typed is still there when the panel goes up. A frontend that set the panel
  straight from `feed` is the bug this replaced.
- **A permission is a decision, not a y/n line.** The same panel a question gets,
  with two rows (`allow`, `refuse`), each naming the keys that send it. Above them
  the call as the row names it and, under that, the reason the gate stopped it --
  what is being allowed first, because that is the thing being decided, then why it
  was stopped. `view::ask_body` is the document and `ask_panel` lays it out; the field
  is empty while it is up, because the field is not where it is answered. Nothing on
  that panel is labelled: a heading over one sentence is a form, and a diff is a diff
  by its colours. The panel is as wide as its content, not as wide as the pane. The
  document scrolls under the rows with pgup/pgdn/home, because a diff cut off at the
  pane is the thing a person deciding on a write has to reach.
- **A permission says nothing after it is answered.** The call's own row is already on
  the screen and the result lands against it, so a notice under it saying `allowed
  shell` was the same fact twice, and in the one row of the transcript with no mark to
  carry. A question still says its answer, because it is the only record of it.

## Enter and the newline key

- **Enter and the newline key.** `\r` is always `KeyCode::Enter`; `0x0A` in
  raw mode is `Char('j') + CONTROL`, not Enter. A newline key needs the terminal
  to report it, and which one it reports depends on the terminal, not on the OS:
  `CSI 13;2 u` (Enter+SHIFT) from a terminal with the kitty keyboard protocol, or
  `1b 0d` (escape, return, which is Enter+ALT) from a terminal that has the key
  mapped. Both are bound. crossterm parses the CSI u form whether or not the
  flags were pushed, and returns `Err` for xterm's older `CSI 27;M;K~` form, so
  an unparseable sequence is dropped rather than fatal.
  - what the terminal *claims* is not evidence. `supports_keyboard_enhancement()`
    answered true on that same terminal while shift-enter arrived as `1b 0d`. It
    was a gate on the start of a live session first (wrong: a terminal that
    answers no can still send the encodings) and a status-line warning second
    (wrong the other way: it was true and the key still failed). Both are gone.
    `clovi --keys` prints the bytes, which is the only honest source, and asking
    it is step one before touching the binding.
  - an unparseable key sequence is dropped, not fatal. crossterm returns `Err`
    for xterm's older `CSI 27;M;K~` form, and `event::read()?` used to turn that
    into the app dying on a keypress.
  - Linux and Windows terminals mostly reach it through alt-enter, since most of
    them send escape for alt and only report a shifted enter from kitty (Windows
    Terminal from 1.25). ctrl-j is bound as the backup, since raw mode makes
    0x0A a key of its own and it is the only spelling that arrives in a terminal
    reporting neither: it was rejected as *the* key, not as a second one, and the
    panel lists it beside shift-enter so the one that always works is not the
    one nobody is told about.

## The Windows console

### A child process gets no console

A process these tools start is given no console of its own, so it cannot write
into the terminal the frontend is drawing in. That matters most for the shell
tool: PowerShell prompts for a missing parameter on the console rather than on
the redirected stream, so a command such as an argument-less `Write-Output`
used to paint "Supply values for the following parameters" across the composer
and leave it there. It runs non-interactively now, which turns the prompt into
an error on stderr, and a launched app is detached from the console for the
same reason.

### Paste

The console input API also has no bracketed paste, so a paste arrives as one key
event per character, newlines included. Clovi asks the console whether more key
presses are queued behind the key it just read: an Enter with the rest of a
block waiting behind it is a line in the message, while an Enter with an empty
queue sends it. That keeps a multi-line paste in one message without guessing
from timing.

### AltGr characters

A layout that puts a character behind AltGr, such as `@` on `Q`, `{` on `7` and `€` on
`E` in German, could not be typed at all. Windows reports AltGr as `Ctrl+Alt`
plus the character the layout produced, and the frontends read any Ctrl as "this
is a binding", so the character was dropped before the composer saw it. Worse,
`@` or `/` at the start of a word opened a menu instead of being typed.

The frontends now treat `Ctrl+Alt` with a symbol or accented letter as AltGr:
that is the character the layout made, so it is typed, and it is never a
trigger. `Ctrl+Alt` with a plain letter, and the non-character keys (Backspace,
the arrows), still bind as before, because a binding is spelled that way and
AltGr's level carries none of those. The rule reads no operating system, but the
`Ctrl+Alt` encoding that makes it necessary is Windows' own.

### Typing `/` in a sentence

`/` at the start of a word opens the command menu, and the space after it used
to go into that menu as a filter, where it matched nothing, leaving the menu up
and owning the keyboard. Enter then reached a menu with no row under the cursor
and did nothing, so `something / something else` could not be sent.

A token ends at a space, so the menu about that token ends there too: a space at
the command menu closes it and is typed as text. Enter at the command menu with
nothing selected sends the message, since an unknown `/word` is prose. A menu
opened by a command has no line of its own and keeps its usual Enter.

### Moving the mouse types into the composer

Moving the pointer over the window could start typing `[<0;35;12M` into the
message box, and from then on no key binding worked. Nothing was being rendered
wrong, and the script that happened to be running was only the last thing to
touch the console.

A console's input mode belongs to the **console**, not to a process. Every program
attached to it reads and can set the same mode, and the mode decides what the next
reader receives. With `ENABLE_VIRTUAL_TERMINAL_INPUT` set, the console stops
handing back mouse records and encodes input as escape sequences instead, so a
move arrives as the characters `ESC [ < b ; x ; y M`. A frontend reading keys
types those into the composer, and the keyboard's own keys stop matching any
binding, because the encodings changed under them. The mode stayed changed after
the process that set it exited, which is why it looked permanent.

Measured on Windows 11: a frontend runs the console in `0x0098`
(`WINDOW_INPUT|MOUSE_INPUT|EXTENDED_FLAGS`), and a grandchild of `shell` set it to
`0x0298` -- the same mode plus VT input -- from a process with no business
touching the terminal. Redirecting `stdin` does not prevent it: that redirects
stdio, and `CONIN$` still opens on the same console.

Two changes, and both are needed. Anything the worker starts now gets **no console
of the frontend's** (`CREATE_NO_WINDOW`, on top of the `DEVNULL` it already had),
so a child has none to open and cannot move the mode; that covers `shell` and MCP
servers. And each frontend takes the console's mode for itself and puts it back if
something moved it (`cuacode::console::Claim`, checked every pass), which also
drops what the drift already encoded into the input queue.

A character handed to the composer is still not proof that a key made it, so
`cuacode::console::Typing` drops a run introduced by `ESC` before it reaches the
field. It is deliberately not a VT parser: a `[`, a `;` or a digit typed by hand
is untouched, which has tests, because a filter that eats honest punctuation
would be worse than the bug.

The claim is measured rather than asserted: `rust/tests/console_claim.rs` drifts a
real console's mode and reads it back after each step. It refuses to run unless
`CONSOLE_CLAIM_OK=1` is set, because a plain `cargo test` in a terminal is attached
to the console the frontend is drawing in.

## The window app

- **A box is a state root, not a label.** `~/.cuacode/hosts.json` names machines a
  worker can run on, and one is chosen at a time. Changing it swaps everything the
  screen is a view of: selection, cache, transcript, and the rail, which comes from
  that worker's own `session.list`. A path is never carried across: the worker
  stamps the directory on its own sessions, `agent::set_cwd` refuses a local one
  when the worker is remote, and `session::terminal_for` drops the cwd from the
  envelope for the same reason. The bug this replaced put a Mac path on a session
  on a Linux box. A frontend that draws from a disk fetches that box's file with
  `Host::read_command` on its own thread (`ask_box`/`apply_box`), never in a frame
  and never on the tick.

  A box's worker is **hosted** on that box, and this frontend is a client of it
  (`Worker::attach`): it runs in a tmux pane there, commands go in with `send-keys`,
  and events come off the end of `~/.cuacode/live/cua.log`. Nothing here is its
  parent, so `ctrl-d`, a quit, or this machine going down ends the view and never
  the work - a turn in flight keeps generating. The worker is started as
  `main.py --detached`, which forces the permission mode to `off`: `bypass` still
  puts some irreversible calls to a person, and that person may be on a plane.
- **The render path does not touch the disk.** `render` runs thirty times a second
  while a hover is travelling, and a frame that opens a file is a frame the
  pointer feels. `app/Cache` reads on a stamp of `(length, mtime)` from the
  window's own clock, and every path that moves the selection re-reads. This is
  measured, not a preference: the old reader parsed a whole `messages.jsonl` per
  frame, which on a 2.8MB session is 0.32s of CPU for every second of hovering.
  The reader takes **the tail** - `TAIL_BYTES`, then the partial line it landed in
  is dropped, or half a JSON object parses as nothing and a row vanishes.
- **Two naps, not one.** 33ms while a blend is travelling or a run is in flight;
  250ms when nothing is. A settled window still has to notice a session being
  written to, and four polls a second is enough to notice that with.
- **A run is one row.** Records are not rows: forty calls between one answer and
  the next fold into one line saying `5 calls · read, edit`, which opens on a
  press. `state::fold` is the only thing that decides this, and it is cached with
  the transcript, not run per frame. A frontend that draws records directly is
  the wall of lines the fold exists to prevent.
- **A list the window offers comes from the source that owns it.** The provider
  registry is read by asking the worker (`python3 -c`, 77ms, offline, no key), not
  by keeping a second copy in Rust: a provider list built from `config.json` alone
  said *one provider* while the worker could reach nine, because a key is reachable
  from either the file or that provider's own environment variable
  (`handler/config.py:api_key` reads both). The models come from the account's own
  history first, newest first, then the registry's shortlist, then
  `model_caps`. No hand-written list of either.
- **A result is a JSON value, not a string.** `messages.jsonl`'s `result` is a
  string for some tools and an object for others
  (`{"ok": true, "app": "Firefox"}`); reading it as a string drew an empty row for
  every object-shaped one, which is most of them. `state::result_line` renders and
  flattens it.
- **Nothing is offered that cannot be done.** The permission modes are the
  worker's own four (`handler/config.py`'s `ask | auto | bypass | off`), the
  providers and models come out of `config.json`, and the location chip locks the
  moment a session is selected, because that is the worker's own rule: `set_cwd`
  only takes a value before the first record. A locked control says it is locked
  rather than going quietly dead.
- **The palette is quoted, not re-derived.** `app/theme.rs` carries superset's
  literals and the file they came from. It may not drift into a second palette.
- The app has been built and looked at. Five traps, each of which cost a build
  to learn:
  - **The projects system already exists in the worker; do not re-invent it.**
    `handler/session/store.py` holds `~/.cuacode/projects.json` (promoted dirs,
    pin order, per-dir names and icons) and `main.py` answers `project.list`,
    `project.add`, `project.rename`, `project.remove`, `project.pin`,
    `project.move` with a `projects` envelope. A project is a directory the user
    promoted, not one derived from a `cwd`; `scripts/lifecheck-projects.py` is
    its real-wire test, 22 asserts. The rail derives its three levels
    from that payload plus each session's `cwd` and adds nothing to the file.
  - **A permission request blocks the worker until the frontend answers it.**
    `main.py`'s `ask_permission` is an `ipc.call` with `timeout=None`, so a
    frontend that ignores the `permission` envelope does not fail loudly, it
    hangs. `agent.rs` answers it with
    `Session::reply(id, "permission", {"allow": bool})`.
  - **The window is opaque on purpose, and that is a decision, not an unfinished
    material.** `WindowBackgroundAppearance::Blurred` blurs the desktop, but on
    this platform it also makes every opaque token render see-through: the rail
    and the transcript showed the app behind them. gpui-pre has no per-element
    backdrop filter either, so a translucent composer would only ever show a
    sharp page through itself. Solid ember, checked against a contrast target in
    `theme.rs`, is the honest answer. The material the old GUI corrected at
    runtime is not corrected here because nothing translucent is drawn over it.
  - **Escape has to live on the root.** The field holds focus while a menu is
    open, so a key pressed into the field never reaches the menu: an escape
    handler on the menu itself would never fire, and a popover could only be
    dismissed by pressing its chip again.
  - Motion is `gpui_base`'s `animation::EffectTransition`, reached as
    `gpui_kit::component::animation::EffectTransition`. `app/motion.rs` is the one
    place that decides a duration, an easing or a curve; the pointer's blends run
    through `motion::mark_on_hover` on the surface itself, and the window's own
    33ms pump keeps it repainting while any blend or a run in flight is alive.
    A second call site with its own numbers is how a window ends up feeling like
    a demo reel.

## GPUI

- The composer is **one card**, and that is superset's own `ComposerBody`:
  `rounded-2xl bg-card ring-1 ring-border`, the editor in `px-4 pt-3.5 pb-1`, the
  footer in `flex min-h-12 items-center gap-2 px-3 pb-2.5`. A bordered field with
  a row of bordered chips under it is what reads as a form and not as a composer.
  Their chips are `PickerTrigger`, which is `variant="ghost"` - a label and a
  chevron, no border at rest.
- `Menu` is gpui's menu-bar type. A local enum of that name shadows it and
  `Menu::new("File")` stops resolving. The app's own is `List`.
- `cx.defer` takes a **one-argument** closure (`&mut App`), not a context. It was
  meant to be the deferral of a disk read out of `render`; every real path already
  syncs the cache, so `app/Cache::sync` is called from the click and the clock and
  `cache_for` is a plain read.
- `track_scroll(&handle)` is what makes the wheel behave in a scroll container.
  Without a handle there is nowhere for the offset to live between frames and the
  page re-derives it from the pointer, which is the "scrolling feels wrong"
  symptom.
- **A `TextRun` background has no padding and no corner.** Inline code drawn as a
  run comes out as a highlighter band hugging the glyphs, so a paragraph is laid
  out as its words instead, one item each in a wrapping row, and a code span is
  an element with `.px_1()` and `.rounded_md()`. `app/md.rs` is where that lives.
- `gpui` on crates.io (0.2.2) is not the line the component library uses. Both
  frontends depend on `gpui-kit`, which pins `gpui-pre` and re-exports the
  framework, `gpui-base` and `gpui-component`. Adding plain `gpui` beside it will
  not resolve, and mixing them is not a version bump.
- **Icons need an asset source, and the component one is not the whole set.**
  `gpui_kit::init` registers none, so every `IconName` draws nothing until the
  application is built `.with_assets(...)`; and `gpui_kit::assets::Assets` (the
  component bundle) has no `X`, so a mark that has to draw wants `AllAssets`.
  A glyph that resolves to nothing looks exactly like a layout bug, and is not
  one.
- **`overflow_y_scroll` and `track_scroll` are on
  `StatefulInteractiveElement`**, so a scroll container needs an `.id(...)`
  before either of them or the method is not found on `Div` at all.
- **`use gpui_kit::*` shadows the builtin `#[test]`** with gpui's own where the
  test-support feature is on, and gpui's wants a context. A test module names the
  parent's items instead of globbing them.
- `h_flex` and `v_flex` are `gpui-base` extensions rather than GPUI itself:
  `use gpui_kit::*` does not bring them in, and `IconName` means two different
  enums depending on which layer it is imported from. The full catalog is
  `gpui_kit::assets::IconName`.
- **A child of a scrolling flex column shrinks unless it says not to.** A tall
  code block was silently squeezed to fit and its text fell out of the bottom of
  its own box, which reads as the text being clipped by a border. Anything in a
  scroller that must keep its height wants `.flex_shrink_0()`.
- **Hover paints the surface, never a band around it.** A `.hover()` on a wrapper
  div washes a full-width rectangle around a card that has its own face; the wash
  goes on the card (in `view`), and the wrapper keeps only the cursor and the
  click.
- **A hex token is written `#rrggbbaa`, never `aarrggbb`.** `app/theme.rs`'s
  `hex()` takes rgb and an alpha separately for that reason: reading a web hex as
  ARGB turns every alpha into the blue channel, and the whole window comes out
  lavender and nearly transparent. That bug happened once and it read as a palette
  mistake, not a parse mistake.
- Motion is `gpui_base`'s `animation::EffectTransition`, reached as
  `gpui_kit::component::animation::EffectTransition`. `app/motion.rs` is the one
  place that decides a duration, an easing or a curve; the pointer's blends run
  through `motion::mark_on_hover` on the surface itself, and the window's own
  33ms pump keeps it repainting while any blend or a run in flight is alive.
  A second call site with its own numbers is how a window ends up feeling like a
  demo reel.
- `app/` reads the state root directly and needs no worker to draw, so a bug in
  it is never the worker's. `CUACODE_HOME` points it at a scratch root, which is
  how its own tests and the empty-state pass run.
