---
name: writing-skills
description: Write a new skill, which is instructions for one kind of job, with scripts and templates if needed. Use when the user teaches you a procedure worth keeping, or when you work out the same steps again and again.
---
A skill is a folder with a `SKILL.md` and any files it needs. Write it to `~/.cuacode/skills/<name>/` with the
file tool. You can load it from your next turn. Never write to the repo's `integrations/skills/`.

Only the name and the description are always in context. The text is loaded when you need it, and the files next
to it are read when the text says so. The description alone decides whether a skill gets loaded, so take the most
care with that.

## SKILL.md

```markdown
---
name: deploying-web
description: Use before pushing to production. Covers the staging check and the rollback command.
---
The instructions, written as commands to the agent that does the work.
```

Say in the description when the skill applies. "Helps with deployment" does not tell an agent when to load it.

## Who can load it

You can load a skill with the skill tool, and the user can load one by typing `/<name>`. Both are allowed unless
the frontmatter says otherwise:

```markdown
disable-model-invocation: true   # only the user can load it
disable-user-invocation: true    # only you can load it
```

Set one only when you have a reason. Only for you fits a skill for a step the user does not think about. Only for
the user fits a report, a mode or a format that they ask for by name. With both set, nothing can load the skill,
and the loader leaves it out.

A third setting puts the whole text in the system prompt:

```markdown
always: true
```

Use it only for a rule that must hold from the start of every turn, such as a house style or a safety rule. It
costs tokens in every request. The user can also do this without editing the skill, by adding its name to
`always_skills` in `~/.cuacode/config.json`.

## Files next to it

Other files in the folder are listed when the skill is loaded, but not read. Say which to read, and when:

```markdown
If the deploy fails, read `rollback.md`.
To check staging, run `python3 <dir>/check.py --env staging`.
```

The skill tool returns the folder's full path as `dir`. Use that path in commands.

Put these in files:
- Long reference material, such as a table of error codes.
- Templates to copy.
- Scripts. If a script can do the step, write the script and not instructions for it.

Keep the text itself short, because all of it is loaded. If it is longer than a few hundred lines, move most of it
to files.

## Writing the text

- Write instructions: "Run the tests before committing". Do not describe the skill.
- Say what goes wrong. If the skill exists because of a mistake, write down the mistake.
- Do not repeat what the tool descriptions say.
- Say when the skill does not apply.

## Check it

Load it with the skill tool and read the result. It should tell you what to do first.
