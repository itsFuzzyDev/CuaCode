---
name: workflow
output:
  output: object
  log: list
  agents: int
active: True
require_permissions: True
backgroundable: True
---
Runs a stored workflow, a script that uses several subagents in a fixed order and combines their results.

Use one when the user names it, or when the job is what a stored workflow does. It can make many model
calls before it returns, so for a small job call the agent tool yourself.

Workflows are Python files in ~/.cuacode/workflows and run with the user's privileges. Run only the ones
listed here, and only when the description says what they do.
