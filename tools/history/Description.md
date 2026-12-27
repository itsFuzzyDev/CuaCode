---
name: history
output:
  text: string
  page: string
  long: string
active: True
---
The compacted part of this conversation: one summary per section, and the original
records behind it.

Read the summary first. `history(id)` returns the topic, when to read it, the short
version and the long one. That is usually all you need, and it costs little.

`history(id, mode="full")` returns the records the section was cut from, a page at a
time. Use it only for exact wording (a command, a path, a number) or to settle a
contradiction. It costs context.

The sections are the past, as they were at the compaction that wrote them. What the
compacted block says about where things stand is newer than any of them.

There is no list action. The index is already in the compacted block, with every
section's id, topic and when to read it.
