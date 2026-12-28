---
name: todo
output:
  todo: list
active: True
---
Keeps your plan for the current task, one list per conversation. It is still there after a reload.

Use it when a task has more than about three steps, or when the user gives you a list. Do not use it for
a single action.

1. `plan` every step you can see before you do any of them. Write short commands, such as "read
   handler/context.py". Check the order, and merge steps that are really one.
2. `start` a step when you begin it. One step is in progress at a time, and starting another sets the
   first back to pending.
3. `done` marks it finished. Do this right after each step. The result names the next one.
4. `note` records something a later step needs, such as a path, a number or a decision.
5. `add` steps you find on the way. `drop` a step that turns out not to be needed, and give the reason,
   because the user may disagree.

Every action returns the whole list. Call `list` when you have not seen it for a while, and always before
you tell the user you are finished. Do not say so while steps are open.

The user reads this list to follow your work. Do not add steps you have already finished, and remove the
ones you gave up on.
