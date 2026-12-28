---
name: file
output:
  content: string
  matches: list
active: True
require_permissions: True
---
Reads, writes, edits, searches and manages text files. Actions: read, write, edit, glob, grep, ls,
mkdir, move, delete, undo. Paths can start with ~, and a relative path starts from the session's
working directory.

read returns the content with line numbers, or only the lines from start to end. A long file is cut
off, and next_start says where to go on.

write replaces the whole file, and creates it and its folders if needed.

edit replaces exact text, in order. Each old string must occur once in the file, unless all is set. If
one edit fails, none are applied. If only the whitespace is different, did_you_mean gives you the
file's own text.

You must read an existing file in this session before you write or edit it, and read it again if it
changed on disk since. write and edit return a diff, and a syntax_error if a Python, JSON, YAML or TOML
file no longer parses.

glob finds files by pattern, such as **/*.py, newest first. grep searches a file or a folder with a
regex. It can ignore case, return context lines, include only some files, or return only paths with
files_only. Both skip .git, node_modules, build output and similar folders unless no_ignore is set.

ls lists a folder. mkdir creates one, with its parents. move renames a file to `to`, which must not
exist yet. delete moves a file to the Trash where there is one, and removes a folder only when it is
empty.

undo takes back the last write, edit, move or delete that this tool made to that path. Call it again to
go back one more.
