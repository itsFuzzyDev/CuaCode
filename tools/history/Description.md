---
name: history
output:
  text: string
  page: string
  long: string
active: True
---
Opens the part of this conversation that was compacted. It is stored in sections, each with a summary
and its original records.

`history(id)` returns the topic, when to read it, a short summary and a long one. Start there. It is
usually enough and it is small.

`history(id, mode="full")` returns the original records, one page at a time. Use it when you need exact
wording, such as a command, a path or a number, or when two sources disagree. It takes much more
context.

A section describes how things were when it was written. The compacted block's own account of where
things stand is newer.

The compacted block has the index, with each section's id, topic and when to read it. There is no list
action.
