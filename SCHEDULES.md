# Scheduled agents

[README](README.md) | [Set up CuaCode](setup.md) | **Schedules** | [Wire protocol](WIRE.md)

A scheduled agent is a prompt that runs on a clock or when a webhook is called. Each one is a folder in `~/.cuacode/scheduled/`, and the folder's name is the job's name. Every run is an ordinary chat, named after the job.

> [!WARNING]
> A scheduled run asks nobody for permission. Give it only the tools it needs with `tools = [...]`.

## Make one

```sh
cuacode schedule new morning      # make the folder
cuacode schedule edit morning     # open PROMPT.md and SYSTEM.md
cuacode schedule run morning      # run it now
cuacode schedule start            # start the scheduler
```

`new` writes three files. A new job is off until you set `enabled = true` in `job.toml`.

| File | What is in it |
| --- | --- |
| `job.toml` | when it runs, and its limits |
| `PROMPT.md` | the task |
| `SYSTEM.md` | standing instructions, added after your own `~/.cuacode/AGENTS.md` |

The scheduler looks at the folders every two seconds, so a change needs no restart.

## job.toml

```toml
when = "0 8 * * *"          # or "every 30m", or at = "2026-11-14 09:00"
prompt_file = "PROMPT.md"   # or prompt = "..." in this file
cwd = "~"
tools = ["WebSearch", "WebFetch", "file"]
permissions = "off"         # required
max_rounds = 10
max_seconds = 600
enabled = true

# hook = true               # POST /hook/<name>, token in .secret
# provider = "ollama"
# model = ""
```

- `tools` narrows what the job can use. Leave it out for every tool, or use `[]` for none.
- `permissions` has to be `"off"`. There is nobody to answer a prompt, so a job with any other value is refused.

Instead of `job.toml`, a folder can have a `job.md`, with the settings as frontmatter and the prompt as the body:

```markdown
---
when: "0 8 * * *"
permissions: "off"
---
A short brief for today: weather, calendar, and the one thing I should not forget.
```

## Give a job its own things

A run has everything in your `~/.cuacode`: skills, subagents, workflows, MCP servers, providers, memory and instructions. A job's folder can add more, for that job only:

| Path in the folder | What it adds |
| --- | --- |
| `providers.toml` or `.json` | providers, with a model, key or `base_url` |
| `mcp/servers.json` | MCP servers |
| `skills/<name>/SKILL.md` | skills |
| `subagents/<name>.md` | subagents |
| `workflows/<name>.py` | workflows |
| `tools/<name>/` | tools |

Each has the same format as in `~/.cuacode` or in this repository's `tools/`. Tools and workflows are code that the agent can run, so only add ones you trust.

## Start one from a webhook

Set `hook = true`. The scheduler listens on `localhost:8765` and other machines cannot reach it, unless you change `~/.cuacode/scheduler.toml`.

```sh
curl -s localhost:8765/hook/deploy \
  -H "X-CuaCode-Token: $(cuacode schedule secret deploy)" \
  -d '{"ref":"main"}'
```

To try it without `curl`:

```sh
cuacode schedule hook deploy --payload '{"ref":"main"}' --wait
```

The prompt can use `{{body}}`, `{{json.ref}}`, `{{header.x-github-event}}`, `{{now}}` and `{{job}}`. A body the prompt does not mention is added at the end and marked as data that is not to be trusted.

## Keep it running

| System | Command |
| --- | --- |
| Linux with systemd | `cuacode schedule install-service` starts it now and when you log in |
| Mac and others | `cuacode schedule start` runs it in the background until it is stopped |

One run happens at a time. Runs that were due while the scheduler was stopped are skipped.

## See what happened

```sh
cuacode schedule list         # the jobs
cuacode schedule watch        # what is happening now
cuacode schedule runs         # past runs
cuacode schedule show <id>    # one run
cuacode schedule logs         # the scheduler's own log
```

`GET /events` on the scheduler is the same stream as `watch`.
