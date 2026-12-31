---
name: shell
output:
  stdout: string
  stderr: string
  exit_code: number
active: True
require_permissions: True
backgroundable: True
---
Runs a command in the user's login shell and returns stdout, stderr and the exit code. Use it for
anything that does not need the GUI, such as files, git, package managers, builds, tests and scripts.

The first command runs in the directory the user started from, or in their home directory. The working
directory carries over between calls, so a `cd` still holds in the next one. Pass cwd to set it. Every
result says which directory it ran in.

timeout is in seconds (default 30, max 600). When it runs out, the command and everything it started are
killed, and the result has timeout: true. A background command has an hour, or up to 6 if you set it.

Pass background: true for a command that takes longer than that, such as a CI run, or when you have
other work to do meanwhile. You get a job id, and the result comes to you when it is done. Never sleep
and then check. Run one command that ends when the thing is done, in the background:
`gh run watch <run id> --exit-status` for GitHub Actions, or `until <check>; do sleep 15; done`. Cancelling the turn kills a normal command but
not a background one.

stdin is closed, so a command that asks something fails. Use flags such as -y. Do not run interactive
commands. Long output loses its middle, so filter it with head, grep or tail. If you detach a command
with `&`, redirect its output (`cmd > /tmp/out.log 2>&1 &`), or the call waits until it times out.
background: true is better, because it keeps the output.

{opening_apps}

Commands run with the user's privileges and cannot be undone. Ask before you delete or overwrite data,
install software or change system settings, unless the user asked for that.
