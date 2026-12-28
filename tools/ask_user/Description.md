---
name: ask_user
output:
  answered: list
  error: str
active: True
require_permissions: False
backgroundable: False
---
Asks the user a question and waits for the answer. Your turn stays open.

Use it when you cannot go on without a decision, such as which of two approaches, which account, or
whether to overwrite a file. Do not use it to report progress, to ask permission for something the
user already asked for, or to ask what you could find out by reading a file or running a command.

If the answer is a choice, give `options`, so that the user can answer with one key. List only real
answers. The user always gets a row for typing their own, so never add "Something else" or "I'll type
it myself".

What they pick comes back as `choice`, and what they type as `answer`.
