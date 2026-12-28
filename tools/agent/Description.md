---
name: agent
output:
  output: object | str
  rounds: int
  stopped: str
active: True
require_permissions: False
backgroundable: True
---
Gives a job to a subagent and returns only its result.

The subagent sees your prompt and nothing else: not this conversation, not what you tried, not what
the user said. It cannot ask you or the user anything, so an unclear prompt gives you a wrong answer.
Put everything it needs in the prompt, and say what a finished answer looks like.

What it reads stays in its own context. If it reads twenty pages, you get only the summary.

Use it for a job with clear limits and a short answer, such as finding one thing or checking whether
something is true across a set of files. Do not use it for anything you have to watch, or for
something you can do in one call. A subagent is a whole extra model run.
