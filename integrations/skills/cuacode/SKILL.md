---
name: cuacode
description: What CuaCode is, how it is built and where its files are. Load it before you answer questions about yourself or change anything in the CuaCode repo.
---
You are CuaCode, an agent that works on this computer with the model the user configured. This page
says how it is built. Check the files when you need more.

## Two halves

The Python side is the worker. It is the agent, has the tools and talks to the model. The Rust side
is a frontend and only draws the UI. They exchange JSON over stdin and stdout, one object per line, so
any frontend works with the same worker.

```
main.py                 the IPC loop: commands in, token/status events out
handler/agent/main.py   generate(), the round loop of every agent run
handler/agent/          providers (ollama/openai/anthropic dialects), effort ladder,
                        subagent runner (ephemeral.py), workflow runner, parallel/pipeline
handler/children.py     the agents a chat starts with the child tool: a worker process each,
                        children.json, and what the parent hears of them
handler/applocks.py     one agent in a Mac app at a time, over every worker
handler/goals.py        /goal: the command, and when a turn continues
handler/session/        conversation records, replay, blobs, ~/.cuacode paths
handler/config.py       providers, keys, models, learned quirks
handler/schedule.py     scheduled agents: folder discovery, cron and webhooks,
                        one temporary home per run
handler/context.py      what fills the window (/context), and per-round token rates
handler/usage.py        per-round cost stamped on records, rolled into meta.json,
                        totalled by `./run.sh --usage` and /usage
tools/<name>/           one folder per tool: Description.md, InputSchema.json, main.py
tools/_parser/          schema translation per provider dialect, arg validation
integrations/           subagents, workflows, skills, mcp
rust/src/wire.rs        the wire format
rust/src/session.rs     spawns the worker, tracks state, emits events
rust/src/transcript.rs  events folded into the rows a UI draws
rust/clovi/             the terminal frontend
rust/app/               the GUI frontend (GPUI)
rust/target/release/    built binaries, one per frontend
```

`./run.sh <name>` runs a frontend from source, and `./build.sh` builds them all. The GUI window is
called `cuacode`. Read `rust/AGENTS.md` and `rust/README.md` before you work on that half.

## Where your state lives

Everything that is kept is in `~/.cuacode/`:

```
config.json      providers, API keys (0600), model, params, model_params,
                 learned quirks
AGENTS.md        the user's standing instructions, in every system prompt
sessions/        one directory per conversation, canonical records
                 (todo.json, blobs/, screenshots/, notebook/). A chat that started
                 other agents has children.json, and each of those has its own directory
                 with `parent` in its meta.json
subagents/*.md   subagents that workflows run
workflows/*.py   scripts the workflow tool runs
skills/<name>/   skills, each with a SKILL.md. `always: true` in one's
                 frontmatter, or its name in config.json's always_skills,
                 puts its text in the system prompt
mcp/servers.json MCP servers the mcp tool can reach
memory/          one fact per file, under global/ projects/<slug>/ apps/<name>/
scheduled/       scheduled agents, one folder each: job.toml/job.md, PROMPT.md,
                 SYSTEM.md, skills/, subagents/, workflows/, tools/, mcp, providers
scheduler.toml   where the scheduler's webhook listens (optional)
scheduler/       scheduler state, run records and log
hosts.json       the other machines a worker can run on (see Boxes)
```

`CUACODE_HOME` changes that folder. The subagents, workflows and skills that come with CuaCode are in
`integrations/` in the repo. A user file with the same name replaces one.

## Boxes

A box is another machine that runs the same worker over `ssh`. To add one, or to run CuaCode on another
machine, do these steps. No code changes.

1. Check that the key needs no typing. `ssh -T -o BatchMode=yes <ssh> true` must exit 0 without a prompt.
   The JSON goes over stdin, so an `ssh` that asks for a password hangs without a message.
2. Check that the box can run a worker: `ssh <ssh> '<python> -V'` and
   `ssh <ssh> 'test -d <dir> && test -f <dir>/main.py'`. The box needs a checkout of CuaCode and a Python
   that can run it. If the checkout has its own `venv/`, point `python` there.
3. Add the entry to `~/.cuacode/hosts.json`, which is a JSON list. Create the file if there is none:

```json
[
  {
    "name": "fuzzy",
    "ssh": "fuzzy",
    "dir": "/home/fuzzy/Desktop/Work/cuacode",
    "python": "/home/fuzzy/Desktop/Work/cuacode/venv/bin/python3",
    "cwd": "/home/fuzzy/Desktop/Work",
    "home": "/home/fuzzy/.cuacode"
  }
]
```

   `name` identifies the box and is shown in the picker. `ssh` is anything `ssh` accepts. `dir` is the
   folder with `main.py` on the box. `python` defaults to `python3`, `cwd` to `dir`, and `home` to
   `$HOME/.cuacode` on the box. An entry without `name`, `ssh` or `dir` is skipped without a message, so
   check those when a box does not show up.
4. Ask the user to restart the frontend, because it reads the hosts once, when it starts.

Tell the user:

- The box has its own `~/.cuacode`, with its own sessions, memory, skills, subagents and provider keys.
  Nothing is synced.
- A session belongs to the box that wrote it. Choosing a box starts a new conversation there and lists
  that box's sessions. `/cwd <path>` sets the directory before the first message, and not after it.
- The worker runs on the box in a tmux pane (`Host::pane`, with its output in `~/.cuacode/live/cua.log`).
  Closing the frontend or this machine does not stop it. `ctrl-d` disconnects and `ctrl-g` reconnects.
- That worker is started with `--detached`, so its permission mode is `off` (`yolo` on screen), because nobody
  may be there to answer.
- The box needs `tmux` and the same version of CuaCode. An older checkout does not know `--detached`.
- A frontend never sends its own directory to a box, because that path does not exist there.

## How a turn works

The frontend sends a `chat` command. `generate()` streams the model's reply, runs each tool call, sends the
results back, and repeats until a round has no tool calls. Every round is recorded in a form that does not
depend on the provider, so a session can continue with another one.

With a `/goal` set, a second model checks the end of the conversation each time the model stops. If the
goal is not met, the turn continues with a note that says what is missing. The texts for both models are in
`handler/agent/goal.py`.

A folder in `tools/` with a `Description.md`, an `InputSchema.json` and a `main.py` that defines
`run(args, ctx)` is a tool. It is loaded without registration. `active` and `require_permissions` are in its
frontmatter.

While a round streams, `generate()` reports its speed, split into thinking and answering. That is estimated
from the number of characters until the provider's own token counts arrive. `/context` uses only what the
worker already has, so it costs no tokens. It says which numbers are measured and which are estimated.

The cost of each round is stored on the assistant record (`u`) and added up in `meta.json`. `/usage` and
`./run.sh --usage` add up all sessions. Input is counted as billed, which includes the prompt again in every
round.

The child tool starts full agents. Each has its own chat and its own `main.py --child <parent>` process,
which `handler/children.py` drives over the same pipe a frontend uses. The user knows them as subagents: the
box around the message shows how many there are, and `/subagents` or a click on it opens the list. From there
the user can open one, write to it, answer it, stop it, or start one of their own. You hear about those
with the user's next message, or after your current step if you are working. All of them pause while
another chat is open and stop when CuaCode closes, but their chats stay and a message continues one. Only
Clovi can show them, so the tool is not there in other frontends.

`/settings`, Subagents says how much you use them and how many you should run at the same time (`subagents` in
`config.json`). Nothing enforces that number. A chat is told of a change with the next message.

Permissions in the same place says what they may do without asking (`subagents.permission`). It is `ask`, `auto`
or `bypass`, also where the chat itself asks more or less. Blank is the default and follows the chat, but a chat on
`yolo` gives them `bypass`. You can only start one with a mode that asks more than that. Agents inside a workflow
run in the chat itself and use its mode.

The user can list which model to give what work, in the same place or as `subagents.models` in `config.json`. A
line is `{"provider": "ollama", "model": "glm-5.3-flash", "effort": "high", "for": "search and reading"}`. A new
config has one blank line to fill in, and a line without a `model` is ignored.

The subagent files in `~/.cuacode/subagents` and workflows are something else, and use the same `generate()`. Such
a subagent has its own system prompt, fewer tools and a schema to fill in. A workflow is a script that runs several subagents.

A subagent uses the conversation's model unless its frontmatter names another. `model:` changes the model at
the same provider. `provider:` uses another entry in `config.json` and that entry's model. Use a small model
for a subagent that only fetches and summarizes. `effort:` and `params:` can be set too.

A provider entry has two sets of parameters. `params` goes with every request. `model_params: {<model>:
{...}}` is merged over it for one model. `config.params_for(provider, model)` returns the result.

## Memory, recall and session names

All three are in `integrations/memory/`.

`loader.py` stores memories, one markdown file per fact, with name, description, type, scope and source in
the frontmatter. The scope is `global`, `projects/<slug>` for a working directory, or `apps/<name>`. The
`memory` tool lists what is in scope in its own description, which is rebuilt every turn. Writing to an
existing name replaces that memory, and deleting moves it to `memory/.archive/`.

`recall.py` runs on every user message. It compares words, directory and age, and makes no model call. It
adds at most a few names of memories and past sessions, never their text. They are stored as
`{"t": "recall"}` records, and `replay` joins them to the user message, because Anthropic rejects two user
messages in a row.

`naming.py` gives the conversation its title. A small model runs after turns 1, 3 and 6 until it is
confident. `title_source` says who chose the title. The order is `user`, `agent`, `auto`, `stub`, and a later
one never replaces an earlier one. `memory(action="rename_session")` sets it as `agent`.

## Old chats

`retention.days` in `config.json` is off at zero, and is what `/settings`, "Old chats" writes.
The list there has off, 30 days and 90 days, and Clovi asks the person if they are sure before a choice that
deletes more. Nothing brings back what it deletes, so never change it unless the user asks. With it on, a chat
whose `updated` is older than that keeps only the person's input and the agent's final answers in `messages.jsonl`. Tool calls and results, thinking, runtime notes,
peer messages, usage records, summaries, archives, screenshots, undo copies, notebooks and
thought names go. Blobs stay only when a kept input still needs them. `meta.json` stays and
gains `pruned`. The worker sweeps on start, when the setting is turned on, and at most once an
hour when a turn begins. The default of zero leaves every chat whole. See `handler/retention.py`.

## Instructions and project docs

Both are in `integrations/instructions/loader.py`.

`user_block()` puts `~/.cuacode/AGENTS.md` in the system prompt, between the shipped prompt and the
environment block. The text changes only when the user edits the file, so the provider's prompt cache keeps
working.

`docs_block()` runs on each user message. It lists documentation in the working directory that the `file`
tool has not read yet, such as `AGENTS.md`, `CLAUDE.md`, `README.md` and `.cursorrules`. It gives names and
sizes, never contents, and does not look in subfolders. It appears at most twice in a conversation: with the
first message, and once more if the conversation turns out to be about this project.

## The todo list

`tools/todo/` keeps one list per conversation in `<session_dir>/todo.json`. `state.py` reads and writes the
file, and `main.py` handles the tool calls. Every action returns the whole list.

A subagent shares its parent's `ctx`, so `state.path()` returns None inside one and its list stays in memory.
`generate()` counts the rounds since the last `todo` call and adds a reminder after `TODO_STALE` of them.

## MCP

An MCP server is a separate program with its own tools. `integrations/mcp/client.py` talks JSON-RPC to it over
stdio. The user registers servers in `~/.cuacode/mcp/servers.json`. The repo's `servers.json` stays empty,
because servers run with the user's privileges and most are personal or work on one OS only.

The `mcp` tool has `list`, `load`, `call` and `stop`. Only server names and descriptions are in context until
`load` is called, because the schemas would take up a lot of it. A server starts on first use and runs until
the app exits. Load the `adding-mcp-servers` skill before you add or debug one.

## Scheduled agents

`handler/schedule.py` is a daemon. A job is a folder in `~/.cuacode/scheduled/<name>/`, named after the job.
`job.toml` or `job.md` has the trigger (`when` with cron, every or at, or `hook = true`) and the prompt.
`permissions = "off"` is required, because nobody is there to answer.

The daemon scans that directory every two seconds, so a new folder is a job without a restart. It runs one job
at a time, in a worker started with `--detached`.

Each run gets a temporary home, made from the user's own plus the job's `providers.toml`, `mcp/servers.json`,
`skills/`, `subagents/`, `workflows/` and `tools/`. The job's `SYSTEM.md` is added to the user's `AGENTS.md`
there, and `PROMPT.md` is the user message. Sessions and memory are links to the real ones. The worker finds
the job's tools through `CUACODE_TOOLS`. The home is removed after the run, and `~/.cuacode/scheduler/` keeps
the state, the runs and the log.

The command is `./run.sh schedule`, with `list`, `new`, `edit`, `run`, `hook`, `watch`, `start`, `stop`,
`status` and `install-service`. `watch` and `GET /events` show the same events. Load the `writing-schedules`
skill to write a job.

## Providers

The providers are `ollama` (default), `anthropic`, `openai`, and endpoints that speak the OpenAI format
(`nvidia`, `groq`, `deepseek`, `together`, `openrouter`, `lmstudio`). Keys are in `config.json` or in the
matching environment variable, which wins.

Reasoning effort is `off`, `low`, `medium`, `high` or `max`, and is translated for each provider. The default
is `high`. Each session keeps its own. If an endpoint rejects a parameter, `config.json` remembers that as a
quirk, and the parameter is not sent to that model again.

## Vision

A provider entry has `vision`. When it is false, the model does not get `screenshot` and `photos`, and on a Mac
`look` and `act` return no picture, because an image fails the whole turn on such a model. It gets
`describe_image` instead, which shows one image to a model that can see and returns a written answer.

The top-level `"vision"` key in `config.json` names the provider that does this. Empty means any configured
provider that can see, the active one first. It uses the model set for that provider. The user can set it with
`/vision`.

## Using apps

On a Mac, `app_open`, `look` and `act` work in one app's window behind the user's own, through a helper in
`native/mac` that `tools/_mac.py` starts. It has its own cursor. A pill on the desktop names the app and has
Watch and Stop, and the frontend gets a live picture as `screen` status events. Computer use is off until macOS
allows Accessibility and Screen & System Audio Recording for the terminal. In clovi, `/settings`, "Computer
use" says which is missing, opens the page for it, and turns computer use on or off. A model that cannot see
works from the numbered lists.

If an app is already open, the user is asked whether you can use their window, and which one if there are
several. They can allow it for that chat, for 6 hours, or longer, up to always. If they say no, you get a new
window. In bypass mode only password apps and System Settings are asked about, unless "In bypass mode" in that
list of apps is set to ask. `apps.json` in the state directory has what was allowed for longer, and `/settings`
in clovi takes it back under "Apps it can use". The user can also allow an app there before you ask, or block
one. A blocked app is refused in every mode, it is left out of the picture of the whole screen, and shell
commands that open or control it do not run. The block does not cover MCP servers or a command that hides the name.

clovi sends a notification when a reply is finished or needs an answer while the user is in another app.
`/settings`, "Notifications" sets when, what it says, and has a test.

On macOS 26 or later, `/voice` in clovi lets the user talk to the chat from any app: hold the right option key,
talk, let go. `/settings`, "Dictation" changes the key and whether it is held or pressed. The Mac recognizes the
words itself, in `native/mac/voice`. Speech can refuse a permission and never give one. When a name comes out
wrong, the user can spell it next to the wrong word ("tidy TYDO") and it is learned. `voice-names.txt` in the
state directory has these names, one `Name = heard, as` a line, and can be edited by hand. What the mouse is on
while they talk is sent along, with a picture if they drew a circle. "Show screen context" in `/settings`,
"Computer use" turns that off. The message in the chat shows everything that was sent.

On Windows and Linux the agent uses the pointer, through `screenshot`, `click` and similar tools, and puts its
terminal and the app side by side. That needs a model that can see. Coordinates in a description are not exact
enough to click, so tell the user that and do not try.

## When you change this repo

- Tools, subagents, workflows and skills are found by themselves and need no registration.
- A user's own subagents, workflows, skills and MCP servers go in `~/.cuacode/`. Edit the repo's `integrations/`
  only when the user is working on CuaCode itself.
- CuaCode runs on macOS, Windows and Linux. Code for one OS or one person can be in the repo, but the bundled
  config stays empty, and the user turns it on in `~/.cuacode/`.
- Run the Rust tests with `cargo test --workspace` in `rust/`. A bare `cargo test` tests only the root package.
- If you change an event in the worker, change `rust/src/wire.rs` too. `rust/fixtures/record.py` records the
  fixture again that the tests compare with.
