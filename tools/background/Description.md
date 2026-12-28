---
name: background
output:
  jobs: list
  job: object
active: True
---
Checks on calls that are running in the background.

A call gets here in one of two ways. You passed background: true to a tool that takes it, or the user
moved a call you were waiting on into the background. The call itself does not change, and its result
is the same.

Actions:

  list    Every job with its state (running, killing, done, error) and how long it has run. Pass
          state to filter.
  output  The result of one job. If the job is still running you get its state and no result. You can
          read it as often as you like.
  kill    Asks a job to stop. Some tools stop within a moment. Others run to the end, and their result
          is thrown away. The answer says which of the two happened.
  wait    Waits until one job finishes, up to timeout seconds (default 30). Use it when you have no
          other work. Do not call list in a loop.

When a job finishes you get one line with its id. Read the result only if your work needs it.

A job ends when the app closes, and job ids are not valid in a later run of the app.
