# The wire

One process. JSON objects in on stdin, one per line; JSON objects out on stdout,
one per line; diagnostics on stderr. Nothing else crosses the boundary: no
sockets, no files a client has to read, no import of anything in this tree.

That is the contract for both doors. A chat is a person sending `chat` and
watching the events arrive. A program is the same thing with nobody at the
keyboard: it sends `chat` with a `policy`, and reads the last event as its
result.

```bash
python3 main.py            # serve
python3 main.py --detached # serve, permission mode forced to "off" (a hosted box)
python3 main.py --child ID # serve one agent that chat ID started (the worker of ID runs this)
python3 main.py --wire     # print the commands this build answers, and exit
```

`--wire` reads the table in `handler/commands.py` that actually serves the
commands, so it cannot describe one that is not there. This file is the part
that table cannot say: the order things happen in, and what a client must answer.

## The envelope

Every line either way is:

```json
{"type": "cmd", "id": "a", "data": {...}}
```

- `type` — what kind of message this is. A `cmd` is a request; `token` and
  `status` are the worker's events; `permission` is the worker asking, and the
  answer carries the same type back. A type the worker does not know is ignored.
- `id` — the client's correlation id. Every event answering a command repeats
  it, so a client can tell one turn's events from the next one's. The worker
  generates ids for events it sends on its own (a title that finished, a
  `permission` request).
- `data` — the payload. Missing `data` (or `null`) reads as `{}`; a `data` that is
  not an object is refused, with an error saying what it was instead. A line that
  is not JSON at all is answered the same way, rather than dropped: a client that
  sent one is waiting on a reply that would otherwise never come.

The first line out is always:

```json
{"type":"status","data":{"state":"ready","session_id":"20261106-103000-ab12",
  "mode":"ask","provider":"ollama","model":"deepseek-v4.1-flash","effort":"max",
  "own":[],"context_max":1048576}}
```

Wait for it before sending anything. `state: ready` is not repeated.

## A command

```json
{"type":"cmd","id":"1","data":{"action":"chat","text":"hello"}}
```

`action` picks the handler. `python3 main.py --wire` lists all of them with the
`data` fields each one reads and whether it answers while a turn is running.
There are five groups:

- **a turn** — `chat`, plus `cancel`, `background`, `permission.mode`.
- **the conversation** — `session.*`, `project.*`.
- **the agents it has started** — `child.*`, below.
- **settings** — `provider.*`, `model.list`, `vision.use`, and `helper.list` /
  `helper.use`: which model looks at images, names steps, summarizes
  the old parts of a compacted chat, approves tool calls and checks goals.
  `helper.use` takes `role`, `name` (the provider, blank for nobody) and `model`, or
  `roles` to give several jobs to one model.
  `compact.list` answers `compaction`: when a chat is compacted by itself, in every chat.
  Each of its `rows` has a `key`: `first`, `again` for the times after that, or `keep`, which is
  how much of the recent end stays as it was. `value` is what is set, `auto`, `same`, `off` or a
  size such as `475k` or `40%`. `at` is the tokens that comes to with this model, 0 where nobody
  knows, and `choices` is what to offer. `window` is the model's context, 0 where nobody knows.
  `compact.set` takes a `key` and a `value`, answers the same, and holds from the next request
  of a turn that is running.
  `retention.list` answers `retention`: `days`, how many days a chat stays whole before it keeps
  only the person's input and the agent's final answers, and `choices`, the numbers of days to
  offer. Zero keeps every part of every chat and is the default. The choices are 0, 30 for a
  month and 90 for 3 months. `retention.set` takes `days`: zero turns it off, a positive number
  turns it on and cleans what is already older at once. It answers the same. When it is on, a
  worker also sweeps when it starts and,
  at most once an hour, when a turn begins. A chat's `meta.json` keeps its name, dates, totals
  and a `pruned` entry; the worker removes the rest from that folder. See `handler/retention.py`.
  `subagents.list` answers with a `status` whose `state` is `subagents`: `use`, which is `balanced`,
  `often`, `most` or `asked`, and `maximum`, how many the agent is told to run at the same time at
  most, or 0 for no number. `subagents.step` takes one of the two as its `key`, turns it on to its
  next choice and answers the same. `models` in it is the list of models that the agent can choose
  from for them, each with `provider`, `model`, `effort` and `for`, and "" for what is not set.
  `subagents.model` changes the ones it names on the `line` with that index, or adds a line when
  there is no `line`. With `remove` it takes that line away. It answers the same. `permission` is the
  permission mode the person gave them, `ask`, `auto` or `bypass`, or "" for that of the chat, and
  `default` is what "" comes to in this chat. In a chat on `off` that is `bypass`. `subagents.mode`
  sets it with `mode`, also for the ones at work, and answers the same. A `--detached` worker refuses it.
  `model.list` takes a provider's `name`, or none for the one in use. It is answered up to
  three times: with the list from last time, with the provider's own, and once more when new
  models have been looked up. All but the last have `more`. `info` has each model's `window`
  and whether it `sees` images, `thinks` and has `tools`, each null or 0 when nobody knows.
  `recent` is what this chat, all chats and the latest chats are on, `recommended` the best of
  the others, `default` the model all chats are on, `efforts` the levels.
  `cache_ends`, beside the settings, after every turn and as `{"state":"cache"}`, is when the
  provider has probably let go of this chat's prompt, in seconds since 1970. It is 0 for a
  chat under 100k tokens and where there is nothing to go by. See `handler/cachelife.py`.
  `replied`, with it, is when the last reply of such a chat was, for one that is opened again.
  `context_used` is how many tokens of the context the chat takes, after every round and when it
  is opened again. It is the provider's count, except between a compaction and the next reply:
  then it is an estimate, and `context_guess` is true. It is absent when nobody knows.
- **the menus** — `command.list`, `skill.list`, `fs.list`, `fs.find`, `dir.list`,
  `provider.list`, `session.list`, `tool.detail`, `context.report`,
  `usage.report`. These are `direct`: the loop is inside a turn for its whole
  length, so anything a person needs to draw *during* one is answered on the
  reader thread instead. `--wire` prints `answers_mid_run` for each. `fs.find` with
  `ahead` is for a menu nobody has opened yet: it asks git and does not search the folder.

### For one chat, or for all of them

`provider.use`, `provider.set` with a `model`, `session.effort`, `permission.mode` and
`helper.use` take a `scope`:

- `"all"` writes `config.json`. Chats that are already open use it from their next turn. A
  chat with its own value keeps that, except the chat the command came from, which drops it.
- `"chat"` saves the value with this chat and leaves `config.json` alone. The chat still has
  it when it is reopened. A new chat does not get it.

A command with a `scope` is answered with a `notice` as well. The header fields carry `own`,
a list of the settings this chat has for itself, out of `provider`, `model`, `effort` and
`mode`. Each row of `helpers` has a true or false `own`.

Without a `scope` the choice is for all chats and there is no notice. `permission.mode` is
different: without a `scope` it covers every chat this worker opens until it exits, and
`config.json` does not change.

An action that is not in the table is answered, not ignored:

```json
{"type":"status","id":"1","data":{"state":"error","error":"unknown action: 'chta'"}}
```

So is a line the worker could not read, and an envelope whose `data` is not an
object; both name the line or the field and the shape that was wanted:

```json
{"type":"status","id":"junk","data":{"state":"error",
  "error":"stdin line 4 is not JSON: Expecting value at column 1 - one JSON object per line"}}
```

A `type` the worker does not know is still ignored. That is not an error to report
-- a newer frontend sending a message this build has never heard of is the
forward compatibility the whole wire is built on.

An exception inside a handler comes back the same way, and the worker keeps
running.

## A turn

Send `chat`. With `"voice": true` in its data the words were spoken, and the model is
told so by a `[voice]` in front of them. `pointed` beside it is what the mouse was on
meanwhile: `{"app", "how": "circled" | "rested", "words": [...], "picture": <base64 JPEG>}`,
the last only for a circle. The model gets the words in a `<pointing>` block and the picture
as an attachment, if it can see. `chat_read` answers with `context`, which is what the model did
get: `{"where", "app", "how", "words", "picture": {"name", "b64"}}`, each only if there is one. A
replayed `user` token has it too, with `picture` only `true`. A typed `answer` to a question can carry it too. What comes back, in this order:

1. `status` — `{"type":"chat_received","status":"..."}` for a `chat` that is
   about to generate. A `/command` that answered the whole message instead gets
   its notice and then `{"status":"idle"}` with a `result` (`stop: "idle"`), and
   no turn happens. That is the second way a turn can be over, so a client that
   waits only for `done` sits on its timeout after every `/cwd`.
2. `token` events, streamed:
   - `{"state":"notice"}` — a `/command`'s answer, or a runtime block put in
     front of the model. `token` is the text. With `compacted` it is what a compaction
     did, live and on a replay: `used` tokens of the context before and `now` after, of
     `window` (`now` is always an estimate, `used` only with `guess`), `freed` (tokens),
     `said` (the person's messages kept),
     `sections` and how many of them `failed` to be summarized, `before` and `after`
     (records), the `note` the model goes on from, and `stale` when that note is an old one.
     `changed` and `read` are paths of files the model changed or only read. It still knows the
     paths but not the contents. `changed_more` counts the changed files that are not listed.
     `skills` has the `name` of each skill it still has, and `whole`, which is false when it was
     given only the path of the skill's file. `subagents` has the titles of the subagents it still
     knows of, and `apps` the names of the apps it used, both newest first. `jobs` has the
     commands that were running in the background, newest first.
   - `{"state":"user"}` — only on a replay, never on a live turn: the client
     drew the user's own line when it sent it. `sender` is `agent` in the chat of a child, for
     what its parent wrote, and is absent otherwise. `voice` is set on one that was sent with it. `mid` is set on one that was sent
     while the turn before it was still running.
   - `{"state":"turn_end"}` — only on a replay, after each turn: `secs`, `tokens`
     and `how` (`done`, `cancelled`, `error`, `max_rounds`, `deadline`). `how` is empty for a
     chat written before endings were, and a figure that is not known is absent.
   - `{"state":"thinking"}`, `{"state":"content"}` — `token` is the text, and
     consecutive ones append. `thinking` is what the model reasoned, when the
     provider reports it, with `secs` on a replay.
   - `{"state":"tool_calls"}` — `token` is an array, in the provider's own
     dialect. Do not parse it; it is for drawing.
   - `{"state":"tool_output"}` — `token` is the tool's name, `index` is the
     ordinal of the call in this conversation (what `tool.detail` takes), and
     `result` is what a row says about it. The full result is in the
     conversation, not on the wire: a tool declares its own `brief`. An edit says
     how many lines it `added` and `removed`.
   - `{"state":"background"}` — a call moved to a job. `token` is the job id. In a client that
     has sent `child.list`, a job that ends when no turn is running starts one by itself. Its first
     token is a `notice` with a `<background_jobs>` block.
   - `{"state":"peer"}` / `{"state":"peer_waiting"}` — another agent spoke,
     or a message is queued behind the round in flight.
   - `{"state":"step_name"}` — the worker's small model named a step of the run.
     `of` is how its thought begins. A long thought gets one while it is still being
     written, and another when it has moved on, so the last one for a thought counts.
     When a conversation is reopened there is no such event: the name is on the
     `thinking` it belongs to, as `name`.
3. `status` events, alongside:
   - `{"state":"usage"}` — the round's counts. Absent counters stay absent.
   - `{"state":"rate"}` — a live estimate while the model is generating, with
     `thinking_tokens` and `reply_tokens` so far.
   - `{"state":"retry"}` — the request failed transiently and is being retried.
   - `{"state":"compacting"}` — the conversation is being compacted. `stage` is `start`, then
     `step` for each of its model calls that comes back (`step` of `steps`), then `done`.
     `step` equals `steps` on a `done` that compacted, and is 0 on one that was stopped or
     failed and changed nothing. `cancel` stops it. A `done` that compacted has the new
     `context_used`.
   - `{"state":"goal"}` — `goal` was set, checked, paused or ended. `{}` means there is none.
     `text` is the goal, `since` when it was set (seconds since 1970), `checks` how many checks
     found it not met, and `checking` whether one is running. `last` is what the latest check
     found missing. `paused` is when it was paused, and is absent when it is not. The header
     fields have the same `goal`.
   - `{"state":"session_title"}` — the conversation was named or renamed.
4. Exactly one terminator:
   - `{"state":"done"}` — the model finished. `msg_count` is the history length.
   - `{"state":"cancelled"}` — the turn was stopped (`cancel`, or a budget).
   - `{"state":"error"}` — the request failed or the turn raised. `token` is all of it and
     `short` a word or two, such as `Rate limited`.

All three carry `result`:

```json
{"state":"done","token":"done","status":"done","msg_count":12,
 "result":{"text":"…the model's last message…","stop":"done",
           "messages":12,"session":"20261106-103000-ab12"}}
```

`stop` is the reason the turn is over, said by the only side that knows:
`done`, `cancelled`, `max_rounds`, `deadline`, `error`. A client that reads
`result.text` and `result.stop` has the whole answer; a client that draws a
transcript reads the tokens and ignores it.

`context.report` and `usage.report` are answered during a turn too, with a `context` or
`usage` event. `page` in it is the whole answer as rows to draw, and `more` is rows to add under
them when the person asks (`handler/page.py` has the shapes). `usage` can come twice: at once, and again when the provider has said what is left
on the account.

A `notice` has a `tone` when it is news: `good` for something done, `warn` for something that
did not work or was left out. Without one it is neither.

### The window the agent is using

On a Mac a turn that uses an app says so, whenever the app or the window changes:

```json
{"type":"status","data":{"state":"screen","on":true,"app":"Safari","window":"Start Page",
 "w":1200,"h":697,"file":"/Users/me/.cuacode/sessions/20261106-103000-ab12/screen.jpg"}}
{"type":"status","data":{"state":"screen","on":false}}
```

`file` is a picture of that window with the agent's cursor in it, at most 1000 pixels wide. It
is replaced, by a rename, up to five times a second while something is happening, so a reader
looks at when it changed and reads it again. It can be missing at first and is gone after `on`
is false. `w` and `h` are the window's own size. A turn that ends, or a worker that dies, means
the same as `on: false`. None of this is stored or replayed, and a frontend that shows no
picture can ignore it.

### A `chat` sent while a turn is running

It waits, and each step of that is a `status` event on its own id:

- `{"type":"chat_queued","command":false}` - it is waiting. Words are read by the model at
  its next round. With `"command":true` it opens with a `/command`, which runs once the turn
  is over.
- `{"type":"chat_read"}` - it was read, or its own turn is starting. Words the turn never
  got to become the next turn, under the same id.
- `{"type":"chat_recalled"}` - it was taken back by `{"action":"chat.recall","id":"<the
  chat's id>"}`. One that has already been read gets no answer.

## The policy: what a program says about a run

Every field is optional, and all of them are additive — a client that sends
just `text` gets an ordinary interactive turn.

```json
{"type":"cmd","id":"7","data":{"action":"chat","text":"summarise the diff",
  "policy":{"tools":["file","shell"],"max_rounds":8,"max_seconds":120}}}
```

- `tools` — the allowlist. Only these tools are offered to the model and only
  these may run. Absent means every installed tool. A name that is not
  installed is refused before the turn starts, as an `error` naming it, because
  an agent with a typo'd toolbox would otherwise spend a turn reporting the
  model's failure instead of the caller's.
- `max_rounds` — a ceiling on model calls. A round that has not opened is not
  counted, so stopping here spends nothing; the turn ends with
  `stop: "max_rounds"` and the history whole. One round is one request, so
  `1` means "no tool rounds".
- `max_seconds` — a ceiling on the wall clock, from the moment the turn starts.
  It is enforced as a cancel, at the same points a cancel is checked: between
  streamed chunks, between tool calls, and inside the retry waits. The turn ends
  with `stop: "deadline"` and whatever it produced so far is kept.

Both ceilings leave a conversation that can be resumed: send another `chat`, or
`session.load` it later. Nothing is rewound.

`text` can also open with inline commands: `/provider fr` switches provider and
ends the turn with `status: idle` and no generation; `/provider fr -s` switches it for
this chat only, which `/model`, `/effort` and `/vision` take too; `/usage` answers and the
rest of the message still goes. A `/name` after any other word is prose and goes
to the model as typed. `command.list` is the list.

`/goal <text>` takes the whole rest of the message as the goal. `goal: <text>` at the start of a
message is the same command, in lower case. The turn it starts does not end while the goal is not
met. Each time the model stops calling tools, a second model reads the end of the conversation. If
the goal is not met, a `notice` says what is missing and the turn continues.

The turn ends when the goal is met, when only the person can go on, when the check gave no answer,
when three checks in a row found that no tool was used, or on `cancel` or a budget. A goal that is met
is removed. Any other goal stays, and the next message continues with it.

- `/goal` and `/goal status` say what the goal is.
- `/goal clear` removes it.
- `/goal pause` keeps it and stops checking. A running turn ends as `cancelled` after its current step.
  Messages after that do not work on the goal.
- `/goal resume` starts a turn that continues with it.

While a turn runs, all of these take effect at its next round.

## Permissions: the one request that blocks

In mode `ask` (and `auto`, when the gate flags a call), a tool that needs
asking sends:

```json
{"type":"permission","id":"<worker-generated>","data":{
  "name":"shell","kind":"permission","args":{"command":"rm -rf build"},
  "preview":{...},"note":"why the gate flagged it"}}
```

and **waits, with no timeout**, until an envelope with the same `id` arrives:

```json
{"type":"permission","id":"<same>","data":{"allow":true}}
```

Nothing else happens while it waits. `cancel` ends the wait (`allow` reads as
false). `ask_user` is the same envelope with `kind: "question"`, plus
`question`, `options`, `detail`, `n`, `of`; the answer is `{"choice": "…"}` or
`{"answer": "…"}`, and a plain `{"allow": true}` reads as the first option.

A program with nobody to ask has three answers, in order of preference:

1. `permission.mode` → `off` before the turn: the gate asks nothing at all. The
   screens call this mode yolo, and the worker takes either name and answers `off`.
2. `permission.mode` → `bypass`: ordinary calls proceed; an irreversible one goes to
   the model that checks tool calls. If that says no, the call blocks until the
   program answers or cancels it.
3. Answer every `permission` envelope as it arrives, with a policy of its own.

`--detached` forces `off` and cannot be talked out of it: a worker hosted on a
box has no person attached by definition, and a gate there is a hang.

A request to use an app has `about`, the app's name, and is a question otherwise.

## The agents a chat has started

The model starts them with the `child` tool, which it only has when the client can show
them. `child.list` is how a client says so. Send it once, after `ready`. It and every change
after it are answered by a `children` event for the chat that is open:

```json
{"type":"children","data":{"children":[{
  "child_id":"20261228-185445-7a0d","title":"Export invoices","state":"running",
  "priority":false,"paused":false,"stopping":false,"model":"deepseek-v4.1-flash",
  "secs":41.2,"started":1798484085,"ended":null,
  "doing":{"what":"call","name":"look","args":{"app":"Safari"}}}]}}
```

- `state` is `queued`, `running`, `waiting_user`, `waiting_parent`, `done`, `failed` or
  `cancelled`. A paused one keeps its state. `secs` is how long it has worked, without pauses.
- `doing.what` is `starting`, `thinking`, `writing` or `call`. A `call` has the tool's `name` and its
  short `args`, and `thinking` may have the name of the `step`. A finished one has `said`, the
  first line of its result.
- `ask` is there while one waits for an answer: the `id` of the request, its `kind`
  (`permission`, `question` or `app`), and `parent`, which is whether the agent is to answer it.
- `priority` is on one that the person started. The agent cannot write to it, stop it or answer it.
- `untold` marks one the agent has not heard about yet. Either the person started it, or it finished
  something the person asked for. The worker tells the agent with the person's next message, or after the
  current step if the agent is working. It never starts a turn for this.

`child.watch` puts one on the screen. It is answered by `child` events, each with the `child_id`:
first `{"opened":true}`, then its chat so far, one `event` at a time, and `{"ready":true}`, or only an `error` when it could not be read. After that
come its events as they happen. An `event` is a whole envelope of the kind that a chat of its own would
send, `permission` included. Three things differ on a `user` token. `running` is on the message
whose turn is going on, with the seconds since it began. `waiting` is on one that it has not read.
And a message that another agent wrote is sent when it is read, because the client did not draw it.
`child.watch` without an id ends this.

- `child.input` writes to one as the person, under the id of the envelope. It is a `chat` like any
  other: read after the step that is running, or the next turn of one that is finished. If you send
  a finished one only a command, such as `/compact`, it runs that and its row stays as it was.
- `child.answer` takes the `id` of a request and the `reply` it is to have. The event
  `{"type":"answered"}` with that id says that the request is over, whoever answered.
- `child.new` starts one with `priority`. `child.cancel`, `child.recall`, `child.background` and
  `child.detail` do for a child what `cancel`, `chat.recall`, `background` and `tool.detail` do
  for the chat.

They run in worker processes of their own, `main.py --child <chat>`, over this same protocol. Opening
another chat pauses them at the next step (`pause`, `resume`), and closing the worker ends them.
`cancel` ends the turn of the chat and stops none of them. `child.mode` is `permission.mode` for a
turn that is already running, and only for them. It is the mode of the chat, or the one set with
`subagents.mode`, and never `off` unless the worker is `--detached`.

## Starting, stopping, and the conversation

- `session.new` — a fresh conversation. The reply is `status` with
  `state: "session"`, plus the new `session_id` and the header fields, then a
  `session_title` with the (empty) name.
- `session.load` with `id` — status first, then the whole conversation replayed
  as the same `token` events a live turn sent (so a client draws it with code it
  already has), then `{"state":"done"}`.
- `session.list` — every conversation's `meta.json`, newest first, without the ones that another
  chat started. Safe mid-run.
- `session.delete` / `session.archive` / `session.pin` / `session.rename` /
  `session.effort` / `session.cwd`.
- `stop` — kill background jobs, commit the session, exit 0. Closing stdin does
  the same: a client that dies takes its worker with it, rather than leaving one
  generating into a pipe nobody reads.

Exit codes: `0` for `stop` or stdin closing, `2` for the removed
`--detach <file>` flag.

### Apps on a Mac

Before the agent uses a window the person has open it asks, as a question like any other. An
answer for longer than the chat is kept by the worker. `app.list` answers with
`{"state":"apps","apps":[{"id":"org.mozilla.firefox","name":"Firefox","left":"5 hours left"}]}`,
and `app.forget` with an `id` takes one back and answers the same. `blocked` in the answer is
the apps that are never used, in any mode, each an `id` and a `name`. `app.block` and `app.allow`
take those two and put an app in that list or in the other one for good, and answer the same.
`app.forget` takes one out of either, and a blocked app has to be taken out before it is allowed.
`app.installed` answers with the apps there are to choose from:
`{"state":"installed","apps":[{"id":"org.mozilla.firefox","name":"Firefox","longer":true}]}`,
where one with `longer` false can only be blocked. `bypass` in the
answer is what bypass mode does about an app that is not in the list: `all` uses it, and `ask`
asks. `app.bypass` with `apps` set to one of those changes it. `use` is computer use itself:
`{"on":false,"missing":["Accessibility"],"who":"iTerm"}`, where `missing` is what macOS has to
allow for `who` first, by its name in System Settings. `app.use` with `on` turns it on or off. With something
missing it stays off, and macOS asks the person and opens the page for the first of them. All of them answer while a turn
runs, and are an error anywhere but on a Mac. A question with `"typed": false` takes only the
answers it lists. An answer to a question that was given out loud
has `"voice": true`, whether it was picked or in words, and never lasts longer than the chat.

## What the wire does not carry

- **Blobs.** An image's bytes live in `messages`, and on disk under the session's
  `blobs/`. A `tool_output` for an image says `{"n": 1}`; a replay names the
  attachment and never sends its bytes: `images` is `[{"name", "file"}]`, where `file` is
  the base64 on the worker's own disk, left out when it is not there.
- **Whole tool results.** A tool declares how much of its result a row needs
  (`Tool.brief`); the full one is in the conversation. `tool.detail` is how a
  client asks for one in full, and it is capped at 20k characters per string.
- **The provider's raw frames.** `state: "model"` names the model that answered.
  Everything else is already folded.

## How this stays true

Two things hold the shapes: `handler/commands.py` is the only place a command is
implemented, and `rust/fixtures/replay.jsonl` is a recording of a real turn that
`cargo test` parses through `rust/src/wire.rs`. A field added to an event is
additive by construction (a frontend reads the keys it knows); a field renamed
shows up as a fixture test failing, which is the point.

To re-record after a deliberate change to the shapes:

```bash
cd rust && python3 fixtures/record.py ../main.py <session-id>
```
