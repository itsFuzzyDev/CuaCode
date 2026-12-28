---
name: skill
output:
  name: str
  instructions: str
  files: list
active: True
require_permissions: False
---
Loads a skill, which is a set of instructions for one kind of job.

The list below has each skill's name and when it applies. If one covers the work, load it before you
start. Load only what you need, because the instructions take up context.

If a skill lists files, they are in its folder. Read the ones its instructions tell you to read.
