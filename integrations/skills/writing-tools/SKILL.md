---
name: writing-tools
description: Add a new tool to CuaCode. Use only when you work on the CuaCode repo itself. A tool is Python that runs in the worker. Subagents, workflows and skills are in ~/.cuacode and have their own skills.
---
A tool is a folder in `tools/` with three files. It is loaded the next time
the worker starts, without registration.

Write a tool only when the agent needs to do something it cannot do yet. For a
job the user wants to repeat, write a subagent or a workflow.

```
tools/<name>/
    Description.md      frontmatter + what the model reads
    InputSchema.json    arguments
    main.py             run(args, ctx) -> dict
```

## Description.md

```markdown
---
name: mytool
output:
  status: str
  count: int
active: True
require_permissions: False
---
What it does, when to use it, and what it does not do. The model gets this text
in every turn, so keep it short.
```

- `output`: the shape of the result. It is not checked. If a value mentions
  `base64`, the tool counts as one that returns an image, and a model that cannot
  see does not get it.
- `active`: `False` loads the tool but does not offer it.
- `require_permissions`: `True` asks the user before every call. Set it for
  anything that changes the machine, costs money or uses the network.

## InputSchema.json

```json
{
    "properties": {
        "path": {"type": "string", "description": "What this is, in the model's terms."}
    },
    "required": ["path"]
}
```

Arguments are validated against this before `run` is called, so a missing or
mistyped field never reaches the handler. Supported: `type`, `properties`,
`required`, `enum`, `items`, `default`, `minItems`/`maxItems`. Defaults are not
filled in, so use `args.get(k, fallback)` in the handler.

The model reads every `description` as an instruction.

## main.py

```python
def run(args: dict, ctx) -> dict:
    return {"status": "ok", "count": 1}
```

- Return a dict. An exception is returned as `{"error": ...}`. Handle the failures
  you expect, and return a sentence that says what went wrong.
- `ctx` carries the frontend's terminal info: `ctx.cwd`, `ctx.self_identity`
  (the frontmost app), `ctx.session_dir`. It may be empty, so do not depend on it.
- Put slow or optional imports inside the function. Every `main.py` runs when the
  worker starts.
- Limit large results and say so in the result, because they go into the model's
  context and to the frontend. A `brief(result)` function in `main.py` returns the
  short form for the frontend.

### Runtime description and schema

If the tool depends on the machine, such as on which subagents are installed,
define one of these in `main.py`:

```python
def describe(body: str) -> str: ...   # body is Description.md's text
def schema() -> dict: ...             # replaces InputSchema.json
```

Both are called every turn, so changes show up without a restart. Keep them fast,
and never let them raise. To vary one part of the text, put a slot such as
`{opening_apps}` in `Description.md` and fill it in `describe`. `tools/shell` does
this, and `tools/agent/main.py` is a complete example.

## Check it

```bash
python3 -c "
from tools.loader import load_tools, dispatch
reg = load_tools('tools')
print(dispatch(reg, '<name>', {...}))"
```

Then check the frontend renders it: `rust/src/transcript.rs` folds a record into
a row, and `rust/fastrs/src/view.rs` decides how that row reads. A tool the fold
has no case for is shown as `key=value`.
