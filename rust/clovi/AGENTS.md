# Clovi

One chat in a terminal, over the same worker as quik. `rust/AGENTS.md` governs the
tree; this file governs `rust/clovi/` and wins where the two disagree.

It exists because the design breaks quik's rules on purpose: round corners, a bordered
pill, amber, real icons. Do not "fix" them back, and do not carry them into quik.
The mockups are written out in `docs/clovi-plan.md`.

## The screen

1. **The chat is the past and the pill is the present.** Anything still going on is
   said in the pill and nowhere else. When it is over it is a line in the chat.
   It is in the top edge of the message's box, so it takes no rows and nothing moves when
   work starts or ends. What is being done is on the left. The figures are on the right,
   the time last, so that none of them moves another. That is on trial. `CLOVI_PILL=box` gives it a box of its own again,
   where the window has room for one.
2. **Work is one line, called what it was for.** `Reading the news articles   10
   commands, thought for 7s`. The name is from the worker's small model and comes a moment
   late; without one the line says what was done. A long thought has one while it goes on,
   and the pill says it. A click opens it, and a thought in it
   opens by itself. `cuacode::steps` groups the rows and owns every word for a call, so a
   word is changed there and never here.
3. **Grays carry the words, colour says what kind.** Each kind of work has one colour,
   `theme::work`, for its mark, its verb and its light. White is for what matters most.
   Amber means it is yours to act on. Green and red are what changed and what broke. Every
   colour is in `theme.rs`.
4. **Light goes over what is alive.** `shimmer` for words and `orbit` for the pill's
   border, over what is being worked on, waits for you, or just ended. It changes colours
   and never characters or places, and what is over is still. Anything new that moves is
   in `App::moving`, or it stops halfway.
5. **Borders are for the message, the pill, a panel that needs an answer and the
   preview beside the rail.** Lists, help and settings have none.
6. **Nothing is made up.** A time, a count or an ending the worker did not send is left
   out. An estimate has a `~`.
7. **Nothing that was typed is lost.** Not to a resize, a panel, an update or a failed
   send.

## Words

- Plain sentences that say what happened and what to do next. Not `key: value - aside`.
- Compaction is called compacting, everywhere a person or a model reads it.
- The header's update wording is the mockup's, so leave it.
- No tests on wording, only on what decides it.

## Files

- `main.rs` - flags, the terminal, the loop, and starting again after an update.
- `app.rs` - everything the screen knows, and what a key, a click or an event does.
- `draw.rs` - one frame. A clickable thing records its place as it is drawn, in
  `Hit`, and the mouse looks there. There is no second copy of the layout.
- `chat.rs`, `blocks.rs` - the turns as lines at a width.
  A frame lays out only what changed since the last one. What a block is drawn from is in
  `Made`, so anything new that changes how one looks goes in there, or it stays as it was.
- `composer.rs` - the message: characters and chips, the caret, wrapping.
- `restart.rs` - `/restart`. The newest version is tried with a copy of the chat before this
  one leaves, and one that breaks later goes back to the copy of the one before.
- `menu.rs` - the lists, how they are ordered, and the settings.
- `prose.rs` - what models write around markdown, made into the markdown `rust/term` draws.
  Its links are the chat's own: a click opens them and pointing says where they go.
- `rail.rs` - the marks beside the chat, in pixels where the terminal shows pictures
  (`icons::Strips`) and in characters elsewhere. Look at both.
  A mark is longest for the message being read, less so for the others on the screen.
- `pill.rs`, `copy.rs`, `icons.rs`, `theme.rs`, `keys.rs` - one each.
- `when.rs` - the time of day a turn ended, on this machine's clock, with its date once
  that is another day or eight hours ago.
- `update.rs` - building the next version and putting it in place.

Wrapping, markdown, key parsing, the pages of `/context` and `/usage` and the permission panel's text are in `rust/term`.

## Rules that differ from the tree's

- **Enter on a command runs it.** The tree says a menu writes text. Here enter fills in
  the line and sends it, and the worker still parses it. In the middle of a sentence it
  only completes the name.
- **What is sent during a turn waits above the message**, and goes into the chat when the
  worker says it was read. The worker does the holding, commands included, so nothing
  is kept back here. Up with nothing typed, or a press on it, takes the newest one back.
- **A notice says what kind of news it is**: a green tick for something done, a blue dot
  for something to know, an amber mark for something that did not work. None of them is gray.
- **The keys file is `~/.cuacode/clovi-keys.json`**, not quik's.

## The updater

- Never test it on a checkout somebody uses. Clone one, commit to its origin, and set
  `CUACODE_HOME`.
- Nothing in the checkout moves until the new version has been built in
  `rust/target/next` and has run once. Then it is a fast-forward or nothing.
- The log is kept only while there is a failure to explain. `/doctor` shows the reason.

## Checking a change

    cargo test -p cuacode-clovi
    ./run.sh clovi --frame 100x40 --fixture rust/fixtures/replay.jsonl

`--frame` prints one frame and needs no terminal. Icons need a terminal that speaks the
kitty graphics protocol, and every other one gets characters instead: look at both.
