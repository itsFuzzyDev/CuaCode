# Clovi

One chat in a terminal. `rust/AGENTS.md` governs the
tree; this file governs `rust/clovi/` and wins where the two disagree.

Round corners, a bordered pill, amber and real icons are on purpose. Do not "fix" them.
The mockups are written out in `docs/clovi-plan.md`.

## The screen

1. **The chat is the past and the pill is the present.** Anything still going on is
   said in the pill and nowhere else. When it is over it is a line in the chat.
   It is in the top edge of the message's box, so it takes no rows and nothing moves when
   work starts or ends. What is being done is on the left. The figures are on the right,
   the time last, so that none of them moves another. That is on trial. `CLOVI_PILL=box` gives it a box of its own again,
   where the window has room for one.
   There are three exceptions.
   The first is the end of the chat (`chat::now`). An open line of work lists the live thought or
   the running call as its last step. With no line of work right above, either one gets its own line.
   Under a closed line of work only the newest words of a thought show, and a running call is just
   the light on that line.
   The second is the window the agent works in. It is over the message while the agent
   is in it. The pill says which app that is when there is no call or named thought to say, for
   a terminal that draws no pictures. The third is the words somebody is saying. They
   are in the message's box, in gray, after what is typed there.
2. **Work is one line, called what it was for.** `Reading the news articles   10
   commands, thought for 7s`. The name is from the worker's small model and comes a moment
   late; without one the line says what was done. A long thought has one while it goes on,
   and the pill says it. A click opens it, and a thought in it
   opens by itself. A thought can be opened while the model writes it, and the view then follows
   the newest words. `cuacode::steps` groups the rows and owns every word for a call, so a
   word is changed there and never here.
3. **Grays carry the words, colour says what kind.** Each kind of work has one colour,
   `theme::work`, for its mark, its verb and its light. White is for what matters most.
   Amber means it is yours to act on. Green and red are what changed and what broke, and
   red is also yolo. Every colour is in `theme.rs`.
4. **Light goes over what is alive.** `shimmer` for words and `orbit` for the pill's
   border, over what is being worked on, waits for you, or just ended. It changes colours
   and never characters or places, and what is over is still. Anything new that moves is
   in `App::moving`, or it stops halfway.
5. **Borders are for the message, the pill, a panel that needs an answer, the preview
   beside the rail, a picture and the box that says how many subagents there are.** Lists, help and
   settings have none.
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
- `kids.rs` - the subagents of this chat: what each of them is doing in words, and the lines of
  the board that lists them.
- `composer.rs` - the message: characters and chips, the caret, wrapping.
- `restart.rs` - `/restart`. The newest version is tried with a copy of the chat before this
  one leaves, and one that breaks later goes back to the copy of the one before.
- `menu.rs` - the lists, how they are ordered, and the settings.
- `prose.rs` - what models write around markdown, made into the markdown `rust/term` draws.
  Its links are the chat's own: a click opens them and pointing says where they go.
- `rail.rs` - the marks beside the chat, in pixels where the terminal shows pictures
  (`icons::Strips`) and in characters elsewhere. Look at both.
  A mark is longest for the message being read, less so for the others on the screen.
- `watch.rs` - the window the agent works in: how large it is, and when there is room. Its
  height is from the size of the terminal alone, so that nothing typed, opened or changed in
  that window moves the chat.
- `notify.rs` - notifications: when one is sent, what it says and how it gets on the screen.
- `voice.rs` - talking to the chat: the helper that listens, and what is done with what it
  heard. `decide` is all of the rules and touches nothing.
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
- **The apps it can use for longer than one chat are the worker's list** (`app.list`). It is
  under "Computer use" in `/settings`, and enter on an app in it takes that one back. A worker with no such list
  answers with an error, which is not shown: the row is left out. It is not asked for from another
  computer, where nobody is asked about an app and each command holds the screen for a second.
  Enter held down there, or a double click, takes one back and not the next one too.
  Over them is what bypass mode does about the other apps (`app.bypass`), the worker's to keep too.
  Under them are the apps that are never used. "Allow an app..." and "Block an app..." open a list of
  the apps on this Mac (`app.installed`), and choosing one there goes back to the list it was opened from.
- **Computer use is off until macOS allows it**, and the worker says so (`use` in `app.list`). The
  first row under "Computer use" has that, and enter on it (`app.use`) opens the page in System
  Settings. It is asked for again when the terminal gets the focus back, since that is where they were.
- **The keys file is `~/.cuacode/clovi-keys.json`.** `keys.json` was quik's, which is gone, and is not read.
- **quik and fastrs lead here.** `run.sh` and `run.cmd` start Clovi for either name and set
  `CUACODE_MOVED_FROM`, and the chat says so.
- **The settings are in three groups**: what the agent does, how the app behaves, and this chat. The
  version is under them on a small line (`Item::small`), which enter still updates or checks.
- **A setting with several parts is one row and one list.** "Model & permissions", "Compaction", "Computer use",
  "Date & time" and "Notifications" open a list that stays when something in it is chosen, and esc goes back
  to the settings.
  "Copy what I select" is one thing, so enter turns it in the settings themselves. With it off
  ctrl+c copies it.
  In `clovi.json` each part has its own name: `time`, `date`, `notify_done`, `notify_needs`
  and `notify_words`.
- **The models for subagents are the worker's to keep** (`subagents.model`). They are under "Subagents"
  in the settings, one row each, and `Menu::line` says which one a list is about. A new one is added
  once its model is chosen. What it is for comes from the list or is typed.
- **What subagents may do is the worker's to keep** (`subagents.mode`, `menu::trust`). The worker also says
  what the default comes to in this chat. There is no yolo in that list.
- **Yolo is the one mode that is on the screen**, in red by the model's name (`Hit::Yolo`). The name gets
  shorter before it goes. A press opens the permissions.
- **A choice that deletes more old chats is asked about first** (`menu::deletes_more`, `Kind::Sure`). The
  question opens on no. Nothing that deletes for good is turned with enter in a list.
- **When a chat is compacted is the worker's to keep** (`compact.list`, `compact.set`). The list
  says what is set and, where that is another number, what it comes to with this model. A size that
  is not offered is typed (`Part::sizes`), and the worker says whether it will do. Like the apps, it
  is not asked for from another computer.
- **A question stays in the chat with its answer under it**, on a `└` line. The answer is what went
  to the worker (`Transcript::asked`), so one that was turned down says that nobody answered.
- **A compaction says what the model still knows.** Under its line are the files it changed, the files
  it read and its skills, one line each, with as many names as fit. Opened, it shows the note and all
  of the paths. The subagents and the apps it used have the label of their `Topic`, icon and colours too.
  The worker sends the same lists it gave the model (`compacted` in `WIRE.md`).
- **What a message asks for by its name hangs from it**: each skill that was loaded, and computer
  use and subagents, on a `└` line. "Also sent" is for what nobody asked for. "computer use",
  requests such as "use my computer", and "subagents" light up as they are written (`composer::Topic`,
  `draw::glow`), each in colours and with an icon of its own. The light moves until the agent has finished
  with the message. Every mention is lit, and the first has the icon. `handler/computer.py` and
  `handler/subagents.py` match the same words. Change both sides together, and
  `rust/fixtures/computer_use.json` or `subagents.json`, which the tests of both read.
- **What a message loads has a colour of its own in it**, with a little of it behind the words: a
  file (`theme::file`) and a skill (`theme::skill`), only one that there is. Something new that a
  message can load by its name gets one too, and a `└` line. Those are still. Only a `Topic` moves.
  `/goal` is the only command with a colour (`theme::goal`), because it is the only one that changes
  what the model does. `goal:` has it too, once words follow (`composer::goal`). `inline.parse` has the
  same rule. Change both together, and `rust/fixtures/goal.json`, which the tests of both read.
- **A subagent is a chat like any other** and is drawn by the same code. `App::view` says whether the chat,
  the board or a subagent is on the screen. What belongs to one chat is in a `Room`, and the chat waits
  in `App::parked` while another view is up, so its events are taken in there and its questions are
  asked there. A new field of `App` that is about one chat goes in `Room` too.
- **Going back stops nothing.** Esc leads from a subagent to the board and from there to the chat. Only
  ctrl+x stops a subagent, and only that one. An esc that comes too soon after going back is dropped.
- **A subagent is only ever asked about in its own chat.** The box at the message, the board and a notification
  say that it waits. Opened, it asks at once.
- **News of a subagent the person started never starts a turn.** The agent gets it with the person's next
  message. Until then the row over the message shows what is waiting (`Kids::untold`). The worker decides
  what that is (`untold` in `WIRE.md`).
- **What subagents came back with is a line for each** in the chat, which opens on all it said
  (`chat::updates`). What another agent wrote as a message has the robot before it.
- **A goal is a pill over the chat** (`draw::goal_pill`) for as long as it is set. It starts in the empty
  row under the name. The person can drag it anywhere over the chat, and `goal_at` in `clovi.json`
  keeps the place as a share of the room, so that it fits any window. Under the pointer it shows the
  whole goal. A press pauses or resumes it. While nothing works on the goal, the pill says "waiting"
  or "paused" in amber, because the person has to act.
- **What happens to a goal is in the chat.** What a check found missing is on a `└` line, and how the
  goal ended is a notice. The pill at the message says when a check runs. The worker does all of this
  (`handler/goals.py`). Enter on `/goal` in the list writes it out and opens a list of what can follow
  it (`menu::goals`).
- **A selection stays marked** until a key or a press, and the chat goes on under it. The "Reply"
  button by it puts it in the message as a chip (`Chip::Quote`), which goes out as `> ` lines.
- **How the agent looks on the screen is the worker's to keep** (`app.look`, `looks.json`), since
  the Mac helper draws it. The rows say what the worker last said. The size of the
  preview is this screen's own, `preview` in `clovi.json`: what a chat starts with, and ctrl+o
  changes it only for now.

## Notifications

For somebody who is in another app while the agent works. `notify.rs` has the rules and tests
for each. `App` tells it what happened, and `main.rs` sends what comes out between two frames.

- **Done** is a turn that ended by itself, well or not, once nothing that was sent is still
  waiting. A turn that was stopped, a command and a chat that is read back are not told. A turn
  that began without the person is: it is how a command left running says what came of it.
- **Needs you** is a question or a permission, one for each.
- Each waits a second first. An answer, or a turn that goes on by itself, takes it back, and so
  does the person coming back unless the setting is "always".
- Away is what the terminal says with its focus reports. Until it says something the person is
  here. tmux only passes those on with `set -g focus-events on`.
- **The words come from a model and from web pages.** `Note::new` is the only way to make one
  and takes every control character out. The script for the Mac never has them in it. A
  permission says the name of the tool and nothing of what it was given.
- With "Show what it says" off, the name of the chat is left out too.
- `notify::way` picks how, from the environment. Over ssh there is none unless the terminal
  shows it itself, because the Mac it runs on is not the one the person is at.
- No test may show one. `App` only puts it in `notices.out`, and only `main.rs` calls
  `notify::send`.

## Voice

`/voice` turns it on and off, on a Mac and for a chat on this computer. It is kept as
`voice` in `clovi.json`, once it has worked. Hold the key, talk, and let go, or press it to start and again to stop
(`voice_how`). The key is right option, or another of `voice::KEYS` (`voice_key`). With another key
it is somebody's shortcut, and nothing is heard. It works from any app. "Dictation" in the
settings has all of it but what the mouse is on, which is under "Computer use".

- The listening is done by a program of its own, `native/mac/voice`. Clovi runs its
  `build.sh`, starts what that names and reads one JSON object a line from it: `ready`,
  `listening`, `words`, `said`, `dropped` and `error`. It ends when its stdin closes, so
  nothing else has to end it. One that ended is not started again until somebody asks.
  Where it was left on and fails at a start, `/voice` tries once more, and is off if that
  fails too. Without the microphone or Accessibility it ends before it is `ready`, so voice is
  never on. Turned on by hand (`--asked`), it opens the page for it in System Settings.
- **The microphone** (`voice_mic`, `Mic.swift`) is the one of the system unless one is chosen, and
  also while the chosen one is not connected. The helper says which there are (`mics`). It is opened
  anew for every time somebody talks, because one that is kept hears nothing once headphones with
  another sample rate are connected.
- **What else is playing** (`voice_background`, `Background.swift`) goes on, is muted or is paused.
  It is played again only once an app that was playing has stopped, so that music that was
  paused before never starts. `voice-muted` in the state directory names an output that is muted, and
  the next helper takes it back if this one was killed.
- `voice-chat` in the state directory has the pid of the chat last used, which is the one
  that is talked to. It is written when voice starts, when the terminal gets the focus and
  at a key.
- **Speech never allows a tool.** A lone no refuses it. A yes does nothing, because it can be
  misheard and what it would allow may not have been seen. An answer to a question goes to the
  worker with `voice`, picked or in words, so that it can tell.
- **Words are only words.** A `/` at the start and a word that starts with `$` or `@` are put
  in quotes, so none of them runs a command or loads a skill. The way a message is sent stays
  the same for all of them.
- Words are sent only when nothing is typed and nothing is open. Otherwise they are added to
  the message and wait there.
- **Names** are the helper's (`Names.swift`): from what the newest chats have that no dictionary
  does, and from what somebody spelled out, in `voice-names.txt`. An ordinary word is put right
  only if it was heard for that name before and stands where a name would. Before changing a limit
  there, try it on real messages: too loose makes one name into another.
- **What the mouse is on** goes along with the words (`Pointer.swift`, `pointed`), unless "Show
  screen context" is off, which is `voice_point`. It is looked at only for words that are sent. There is
  a picture only for a circle, only where macOS allows pictures already, and only when all of what
  is there was gone through and has no password field. Nothing in the terminal this chat runs in
  goes along, resting or circled, because the agent cannot use that app. The worker writes the
  sentence about it.
- **A spoken message shows what the model got with it**, all of it: where they were, what the mouse
  was on and the picture. That is only ever what the worker says it sent (`context`), and never
  what this screen thinks it did.
- **The pill** (`Pill.swift`) shows the newest four lines and what would go along, with a button for
  everything that can be done about it. A mouse that is moved onto it holds the message back.
- `/restart` tries the next version with a copy of the settings, out of sight. Voice is
  started by the loop in `main.rs` and not by `App::live`, so that it does not listen too.

## The updater

- Never test it on a checkout somebody uses. Clone one, commit to its origin, and set
  `CUACODE_HOME`.
- Nothing in the checkout moves until the new version has been built in
  `rust/target/next` and has run once. Then it is a fast-forward or nothing.
- The log is kept only while there is a failure to explain. `/doctor` shows the reason.

## Checking a change

    cargo test -p cuacode-clovi
    ./run.sh clovi --frame 100x40 --fixture rust/fixtures/replay.jsonl

`fixtures/watch.jsonl` is written by hand, for a turn that is working in an app. Its picture
is `/tmp/cuacode-watch/screen.jpg`, and any JPEG moved there is shown.

`--frame` prints one frame and needs no terminal. Icons need a terminal that speaks the
kitty graphics protocol, and every other one gets characters instead: look at both.
