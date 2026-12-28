---
name: writing-workflows
description: Write a workflow, a script that runs several subagents in a fixed order. Use when a job has the same steps every time and one agent call is not enough.
---
A workflow is a Python file with a `run(args)`. Write it to
`~/.cuacode/workflows/<name>.py` with the file tool; you can run it from your
next turn. Never write to the repo's `integrations/workflows/`.

Write one when a job has the same stages every time. For a single agent call, use
the agent tool.

## The file

```python
NAME = "audit"
DESCRIPTION = "What it does and the args it wants. This is what the model reads to decide to run it."

def run(args):
    files = args.get("files") or []
    if not files:
        return {"error": "audit needs {files: [str]}"}
    log(f"reviewing {len(files)} file(s)")
    found = pipeline(files, lambda f, _item, i: agent("reviewer", f"Review {f}"))
    return {"issues": [x for r in found if r for x in r.get("issues", [])]}
```

No imports. `agent`, `parallel`, `pipeline`, `log` and `AgentSpec` are already
in scope. Standard Python otherwise.

## The verbs

- `agent(name_or_spec, prompt, **overrides)` runs a subagent and returns its
  output, or `None` if it failed. Overrides are spec fields, such as
  `effort="high"` or `max_rounds=20`. For an agent that only this workflow uses,
  pass an `AgentSpec(...)`.
- `pipeline(items, *stages)` takes every item through every stage. Items do not
  wait for each other. Each stage is called with `(previous_result, original_item,
  index)`. Use this by default.
- `parallel(thunks)` runs functions without arguments and waits for all of them.
  Use it only when the next step needs all the results together, such as removing
  duplicates or comparing findings.
- `log(message)` shows the user a line of progress.

If you only map or filter between two `parallel` calls, use a pipeline and do that
in a stage.

## Rules

- A failed agent is `None` in the results. Filter first: `[r for r in results if r]`.
- If you leave items out, such as all after the first ten, `log` it.
- Give every loop an exit condition. `MAX_AGENTS` (60) only stops a runaway loop.
- Skip a stage that has nothing to do, such as combining zero results.
- `parallel` inside a `pipeline` stage multiplies the threads. That works for tens
  of items and not for thousands.

## Check it

Run it once with real args through the workflow tool. The result has `log`
and `agents`. If `agents` is much higher than you expected, a loop does not exit.

`integrations/workflows/research.py` is a complete example.
