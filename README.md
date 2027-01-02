# CuaCode

**[Set up CuaCode](setup.md)** | [How it works](#how-it-works) | [Use it](#use-it) | [Schedules](SCHEDULES.md) | [Work on it](#work-on-cuacode)

> [!WARNING]
> CuaCode is a work in progress, and it controls a real computer. Back up anything you care about, and read a permission prompt before you say yes. See [Current limits](#current-limits).

CuaCode is an AI agent that runs on your computer and uses it. It reads and writes files, runs commands, opens apps, clicks, types and looks at the screen. You watch it work in a terminal and can stop it at any time. On a Mac it uses apps behind your windows, with a cursor of its own, so you can keep working.

![CuaCode running in a terminal](demo.png)

Ask it for things like these:

- "find every file over 100 MB in my home folder and tell me which are safe to delete"
- "this test is failing, find out why and fix it"
- "open the invoice pdf and pull the totals into a table"
- "watch that page and tell me when the price drops"

## How it works

- **The worker** is the agent. It is a Python program that talks to the model, runs the tools and keeps the chat.
- **A screen** is what you look at. It starts a worker and draws what the worker says. The default is Clovi, in the terminal.
- **The model provider** is an account you choose. CuaCode has no model of its own.

```mermaid
flowchart LR
    S["Screen (Clovi)"] <-->|"JSON lines"| W["Worker"]
    C["Scheduler"] -->|"starts"| W
    W <-->|"HTTPS"| M["Model provider"]
    W --> T["Files, shell, web and apps"]
```

The screen and the worker only share the [wire](WIRE.md), so you can write a screen or a client of your own. The worker can also run on another machine over ssh. Add that machine to `~/.cuacode/hosts.json` and it shows up as a place to work, with its own chats and memory.

## Install

You need Python 3.10 or newer, and Rust to build the screens. There are no prebuilt binaries.

```sh
git clone https://github.com/itsFuzzyDev/CuaCode.git
cd CuaCode
./install.sh
cuacode
```

[setup.md](setup.md) has a short page for each system, and the step where you choose a model.

| Step | Guide |
| --- | --- |
| 1. Install it | [Mac](setup/mac.md), [Linux](setup/linux.md) or [Windows](setup/windows.md) |
| 2. Choose a model | [Choose a model](setup.md#choose-a-model) |
| Let an agent do the setup | [Agent prompt](setup/agent.md) |

## Use it

```sh
cuacode                  # start a chat in the terminal
cuacode clovi --resume   # continue an earlier chat
cuacode schedule         # run agents on a clock or from a webhook
cuacode doctor           # show this version and check for updates
cuacode --usage          # show how many tokens your chats have used
cuacode --list           # show every command
```

In a chat, three characters open a menu:

| Type | To |
| --- | --- |
| `/` | run a command, such as `/provider`, `/permissions` or `/help` |
| `$` | load a skill |
| `@` | name a file |

Clovi is the screen in the terminal. `cuacode quik` and `cuacode fastrs`, which it replaced, start it too. There is also a window, `cuacode cuacode`, which is parked.

### What it asks before it does

Writing files, running commands, fetching pages and using apps can do harm. The permission mode says which of those come to you first. Set it with `/permissions`.

| Mode | What it does |
| --- | --- |
| `ask` | Shows you each of those calls and waits. |
| `auto` | Runs plain work by itself, such as searches, `git commit` and changes in the chat's folder. `git push`, `sudo` and key files always come to you. A small model looks at the rest and brings you what it is unsure about. |
| `bypass` | Runs everything except risky deletes. The small model checks each `rm -rf`, lets ordinary cleanup run and asks you about the rest. |
| `yolo` | Asks nothing. Config files and scheduled jobs call it `off`. |

Clovi shows a red `yolo` beside the model's name while that mode is on. Subagents have the mode of the chat, and `bypass` when that is `yolo`. To give them another one, open `/settings`, then Subagents, then Permissions.

In every mode but `yolo`, only you can approve wiping a disk, your home folder or your keys. If the small model fails, you get asked.

### Make it yours

Put any of these in `~/.cuacode/`. They work from the next message, with no restart. Yours win when a name clashes with one that ships in `integrations/`.

| What | Where | What it is |
| --- | --- | --- |
| Instructions | `AGENTS.md` | how you want it to behave, in every chat |
| Skill | `skills/<name>/SKILL.md` | instructions it loads only when they are needed |
| Subagent | `subagents/<name>.md` | one step of a workflow, with its own job and tools |
| Workflow | `workflows/<name>.py` | several subagents in a fixed order |
| MCP server | `mcp/servers.json` | tools somebody else wrote |
| Scheduled agent | `scheduled/<name>/` | a prompt and what starts it, see [Schedules](SCHEDULES.md) |

[integrations/README.md](integrations/README.md) has the format of each. A tool of your own is a folder in this repository's `tools/`, and the `writing-tools` skill walks you through it.

## What it keeps

Everything is in `~/.cuacode`. Set `CUACODE_HOME` to move it.

| Path | What is in it |
| --- | --- |
| `config.json` | your provider, keys and settings |
| `sessions/` | one folder for each chat |
| `memory/` | what it learned about you, one small file for each fact |
| `scheduled/`, `scheduler/` | your scheduled agents, and the record of their runs |

Your messages, and the files and pictures the agent looks at, go to the model provider you chose. API keys are in `config.json` as plain text, in a file only you can read.

## Current limits

- You build it from source. There are no releases.
- Using apps in the background works on a Mac only. On Windows and Linux the agent moves your real pointer and types into the window in front.
- Talking to a chat needs macOS 26 or later.
- Clovi can update itself on a Mac and on Linux. On Windows, close it and run `cuacode doctor --upgrade`.
- The window (`cuacode cuacode`) is parked, and is not built on Windows.
- Scheduled agents run one at a time and ask nobody for permission. Only Linux has a service that starts the scheduler for you.
- Tests are run by hand. There is no CI yet.

## Work on CuaCode

Read [AGENTS.md](AGENTS.md) first. It has the map, the commands and the rules, for people and for agents.

| Document | What it covers |
| --- | --- |
| [WIRE.md](WIRE.md) | the protocol between a screen and the worker |
| [rust/README.md](rust/README.md) | the screens |
| [rust/NOTES.md](rust/NOTES.md) | why the Rust half is the way it is |
| [integrations/README.md](integrations/README.md) | skills, subagents, workflows and MCP servers |
| [tools/README.md](tools/README.md) | the tools |

## License

Free to use, copy, change and share. Not to be sold, and keep the credit. See [LICENSE](LICENSE).
