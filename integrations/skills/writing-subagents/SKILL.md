---
name: writing-subagents
description: Write a subagent, a reusable step for workflows. Use when several workflows need the same specialist. To hand work to another agent right now, use the child tool and not this.
---
A subagent is one markdown file. The frontmatter configures it, and the text is
its system prompt. A workflow calls it by name with `agent("<name>", prompt)`.

Write it to `~/.cuacode/subagents/<name>.md` with the file tool. You can use it
from your next turn. Never write to the repo's `integrations/subagents/`.

## The file

```markdown
---
name: reviewer
description: One line. Say what it does and what it returns.
tools: [file, shell]
effort: low
max_rounds: 8
output:
  properties:
    verdict: {type: string, description: What you concluded, in one sentence.}
    issues:
      type: array
      items: {type: string}
      description: One per problem found. Empty when there are none.
    confident: {type: boolean, description: False when you had to guess.}
  required: [verdict, confident]
---
The system prompt goes here. Write it as instructions to the agent, not as a
description of it.
```

## Fields

- `tools`: names from the tools list. `[]` or no key means none, which is enough
  for an agent that only works with text you give it. `"*"` means all. List as
  few as the job needs.
- `effort`: `off`, `low`, `medium`, `high` or `max`. Use `low` for reading and
  extracting, and `high` only for difficult decisions.
- `max_rounds`: the limit. The subagent then returns `stopped: "max_rounds"` and
  what it has. An agent without tools needs 2-3, and one that fetches pages 8-12.
- `output`: the schema it must fill in. Without it you get its final text.
- `provider` and `model`: optional. The default is the active one.

## The output schema

The agent returns its result by calling a `submit_result` tool made from the
schema. Everything else it writes is thrown away. If it cannot fill in a field
truthfully, it will make something up, so:

- Give every field a `description`. The agent reads it as an instruction.
- Give it a way to say no, such as a `found` or `confident` boolean, or an array
  that can be empty.
- Put a field in `required` only if it always has a true value.
- Supported: `type` (string/number/integer/boolean/object/array/null),
  `properties`, `required`, `enum`, `items`, `default`, `minItems`/`maxItems`.
  Nothing else is checked.

## Writing the prompt

The subagent sees only this system prompt and the prompt the caller sends. It does
not see the conversation or the screen, and it cannot ask a question.

Write what a finished answer looks like. Say that it may return nothing when the
material does not give an answer, and how.

## Check it

Run it once through a workflow on a real input before telling the user it
works. Look at `stopped`. `submitted` is good. `max_rounds` means the limit
is too low. `no_calls` means that it never returned a result, often because the
prompt and the schema ask for different things.
