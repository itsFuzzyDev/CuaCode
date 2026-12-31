"""Is this shell command one that only looks at the machine?

A yes here skips the permission prompt, so anything not understood (an unknown command, a construct the tokenizer cannot take apart, a flag not on the list) comes back unsafe and the user is asked as before, and the list grows only by deliberate addition.
Three checks, in order: the raw text for redirects and command substitutions, which make the tokens meaningless; each segment split on its separators, since `date && rm -rf /` is not the `date` its first token says; each command's name against the read-only set, then its flags, since half of them have a mode that writes.
`destructive` asks the opposite question with the same tokenizer, because bypass mode asks nothing and this is then the only thing between the user and the machine, so it names the few calls there is nothing to undo after. A model checks those first, except the ones `person_only` keeps for the user.
"""
import os
import re
import shlex

from tools._safety import paths, rules

# Commands whose every invocation only reports: a command belongs here when no flag
# makes it write, and in a CHECKS entry when one does.
READ_ONLY = {
    # where am i / who am i. `cd` holds for the next command and changes nothing by itself
    "cd", "pwd", "date", "whoami", "id", "groups", "hostname", "uname", "uptime",
    "cal", "locale", "arch", "sw_vers",
    # looking at the filesystem
    "ls", "tree", "stat", "file", "du", "df", "basename", "dirname",
    "realpath", "readlink", "wc",
    # reading
    "cat", "bat", "head", "tail", "nl", "less", "more", "column",
    # filtering
    "grep", "egrep", "fgrep", "ag", "ack", "cut", "tr", "uniq", "comm", "join",
    "paste", "fold", "rev", "tac", "diff", "cmp", "strings",
    # trivia
    "echo", "printf", "seq", "true", "false",
    # what is installed / what is running
    "which", "whereis", "type", "ps", "pgrep", "shasum", "md5", "md5sum",
    "sha1sum", "sha256sum",
}

# Constructs that make the token list a lie, checked against the raw string, quotes and
# all: a `>` inside a quoted grep pattern is still flagged, one needless prompt the price.
_RAW_BAD = (
    (">", "redirects output"),
    ("<", "redirects input"),
    ("`", "runs a command substitution"),
    ("$(", "runs a command substitution"),
    ("${", "expands a variable"),
    ("$[", "expands an expression"),
)

# A redirect that only throws output away or joins the two streams. It is so common that without
# this most commands that only look would be asked about.
_QUIET = re.compile(r"(?:(?<=\s)|^)(?:[12&]?>{1,2}\s*/dev/null|2>&1|</dev/null)(?=\s|$|[;|&)])")

def _quieted(line: str) -> str: return _QUIET.sub(" ", line)

# The separators a segment may end on. Anything else the tokenizer hands back as
# punctuation ends the analysis rather than being skipped over.
_SEPARATORS = {"|", "||", "&&", ";", "&", "|&", ";;"}

def _git(argv: list[str]) -> bool:
    """git is not one program, and its subcommands are different answers."""
    args = [a for a in argv[1:] if not a.startswith("-")]
    if not args: return True                      # bare `git`, prints usage
    sub, rest = args[0], args[1:]
    if sub in {"status", "log", "diff", "show", "blame", "shortlog", "ls-files",
               "ls-tree", "rev-parse", "describe", "whatchanged", "cat-file",
               "count-objects", "reflog", "grep", "annotate", "var", "help",
               "diff-tree", "name-rev", "check-ignore", "verify-commit"}:
        return True
    # `git config x y` writes the config; only the readers are safe.
    if sub == "config":
        return any(f in argv for f in ("--get", "--get-all", "--get-regexp", "--list", "-l"))
    # `git branch -d`, `git tag -d`, `git remote add` -- the listing forms have
    # no operand and no flag beyond the display ones.
    if sub in {"branch", "tag", "remote", "worktree"}:
        return not rest and all(a in {"-a", "-v", "-vv", "-r", "-l", "--list", "--all",
                                      "--verbose", "--remote", "--sort"} or a.startswith("--sort=")
                                for a in argv[2:])
    if sub == "stash":
        return bool(rest) and rest[0] in {"list", "show"}
    return False

def _find(argv: list[str]) -> bool:
    """find walks, and then find runs whatever you tell it on what it found."""
    bad = {"-delete", "-exec", "-execdir", "-ok", "-okdir", "-fls", "-fprint",
           "-fprint0", "-fprintf", "-x", "-X", "--exec", "--exec-batch"}
    return not any(a in bad for a in argv[1:])

def _sed(argv: list[str]) -> bool:
    return not any(a == "--in-place" or (a.startswith("-") and not a.startswith("--") and "i" in a)
                   for a in argv[1:])

def _no_flags(*bad):
    """For the readers that grew one flag that writes: `sort -o`, `yq -i`, `rg --pre`, which hands rg a
    program to run on every file it opens. Clusters count, since `-uo out.txt` is `sort -o` with company
    and a check comparing whole arguments alone would wave it through."""
    shorts = {b[1] for b in bad if len(b) == 2 and b[0] == "-"}
    def check(argv: list[str]) -> bool:
        for a in argv[1:]:
            if a in bad or any(a.startswith(f"{b}=") for b in bad): return False
            if a.startswith("-") and not a.startswith("--") and shorts & set(a[1:]): return False
        return True
    return check

def _awk(argv: list[str]) -> bool:
    """awk is a language with a shell in it. The redirect forms are already
    gone with the raw `>` check; these are the two that are left."""
    return not any(re.search(r"system\s*\(|\||getline|ENVIRON", a) for a in argv[1:])

def _gh(argv: list[str]) -> bool:
    """`gh pr list` reports and `gh pr create` opens a pull request, so the
    noun alone does not decide it."""
    args = [a for a in argv[1:] if not a.startswith("-")]
    if len(args) < 2: return False
    if args[:2] == ["run", "watch"]: return True
    return args[0] in {"pr", "issue", "repo", "run", "release", "workflow", "cache"} \
        and args[1] in {"list", "view", "status", "diff", "checks"}

def _subcommand_only(*allowed):
    """For the package managers, where the read-only half is a handful of
    named subcommands and everything else installs something."""
    def check(argv: list[str]) -> bool:
        args = [a for a in argv[1:] if not a.startswith("-")]
        return bool(args) and args[0] in allowed
    return check

CHECKS = {
    "git": _git,
    "gh": _gh,
    "find": _find,
    "fd": _find,
    "sed": _sed,
    "awk": _awk, "gawk": _awk, "mawk": _awk,
    "sort": _no_flags("-o", "--output"),
    "base64": _no_flags("-o", "--output"),
    "jq": _no_flags("-i", "--in-place"),
    "yq": _no_flags("-i", "--in-place", "--inplace"),
    "rg": _no_flags("--pre", "--hostname-bin", "--search-zip", "-z"),
    "npm": _subcommand_only("ls", "list", "view", "info", "outdated", "why", "root", "prefix"),
    "pnpm": _subcommand_only("ls", "list", "why", "outdated", "root"),
    "yarn": _subcommand_only("list", "info", "why"),
    "pip": _subcommand_only("list", "show", "freeze", "check"),
    "pip3": _subcommand_only("list", "show", "freeze", "check"),
    "brew": _subcommand_only("list", "info", "outdated", "config", "--version"),
    "docker": _subcommand_only("ps", "images", "logs", "inspect", "version", "info"),
    "kubectl": _subcommand_only("get", "describe", "logs", "top", "version", "explain"),
    "go": _subcommand_only("version", "env", "list", "doc"),
    "cargo": _subcommand_only("--version", "tree", "metadata"),
}

def _allowed_name(name: str) -> bool:
    deny = rules.extra("shell_deny")
    if name in deny: return False
    return name in READ_ONLY or name in CHECKS or name in rules.extra("shell_allow")

def _segments(line: str) -> list[list[str]] | None:
    """The line as a list of commands, or None when it cannot be read as one.

    punctuation_chars is what makes `a|b` inside quotes stay one token while a bare pipe becomes its
    own; splitting the string first would cut a grep pattern in half."""
    lx = shlex.shlex(_quieted(line), posix=True, punctuation_chars=True)
    lx.whitespace_split = True
    try: tokens = list(lx)
    except ValueError: return None            # unbalanced quote
    out, cur = [], []
    for t in tokens:
        if t in _SEPARATORS:
            if cur: out.append(cur)
            cur = []
        elif re.fullmatch(r"[|&;<>()]+", t):
            return None                       # punctuation with a meaning we do not model
        else:
            cur.append(t)
    if cur: out.append(cur)
    return out

def _unclear(cmd: str) -> str:
    """Why the words of this command do not say all that it does, or ""."""
    cmd = "\n".join(_quieted(line) for line in cmd.splitlines())
    return next((f"{needle} {why}" for needle, why in _RAW_BAD if needle in cmd), "")

def is_read_only(command: str) -> tuple[bool, str]:
    """(safe, reason). The reason is for a log or a test, not for the model, since an
    unsafe answer only ever becomes a prompt the user was going to get."""
    cmd = (command or "").strip()
    if not cmd: return False, "empty"
    if why := _unclear(cmd): return False, why
    # Newlines are separators too, and shlex would glue the lines together into
    # one command whose first token vouches for all of them.
    for line in cmd.splitlines():
        line = line.strip()
        if not line or line.startswith("#"): continue
        segs = _segments(line)
        if segs is None: return False, "this command could not be checked"
        for argv in segs:
            name = argv[0].rsplit("/", 1)[-1]
            if not _allowed_name(name): return False, f"{name} is not on the read-only list"
            check = CHECKS.get(name)
            if check and not check(argv): return False, f"this form of {name} can change things"
            for a in argv[1:]:
                if a.startswith("-"): continue
                if paths.is_sensitive(a): return False, f"touches {a}"
    return True, "read-only"

# What a disk-erasing diskutil subcommand is called. Kept as words rather than a
# prefix match: `diskutil list` and `diskutil info` touch nothing.
_DISKUTIL_WIPES = {"eraseDisk", "eraseVolume", "reformat", "partitionDisk",
                   "zeroDisk", "secureErase", "randomDisk"}

def _rm_wipes(argv: list[str]) -> bool:
    """`rm` with recursion and force both set: the pair that means the answer to "is it
    gone" is yes, whatever it was. Either one alone is recoverable in practice (`rm -r`
    asks about a read-only file, `rm -f` takes files) and neither is worth a prompt."""
    rec = force = False
    for a in argv[1:]:
        if a == "--recursive": rec = True
        elif a == "--force": force = True
        elif a.startswith("-") and a != "-":
            rec = rec or "r" in a[1:] or "R" in a[1:]
            force = force or "f" in a[1:]
    return rec and force

def destructive(command: str) -> str:
    """Why bypass mode must not wave this command through, or "".

    A floor, not a screen: a recursive forced delete, a write straight onto a device, a reformat, and nothing else. Read by
    shape, and a delete hidden inside another command's own string (`bash -c "rm -rf /"`) is not seen."""
    for line in (command or "").splitlines():
        # A line with a redirect in it does not parse, and skipping those is how
        # `rm -rf build 2>/dev/null` was waved through in bypass mode -- the one
        # place this answer is the only thing standing there. Unreadable is not the
        # same as safe: if it cannot be read as one command and it names something
        # that wipes, ask.
        segs = _segments(line)
        if segs is None:
            if re.search(r"\b(rm|dd|mkfs\w*|diskutil)\b", line):
                return "this command could not be checked, and it may delete files"
            continue
        for argv in segs:
            # `sudo rm -rf /` is the same call wearing a prefix: step over the
            # wrappers rather than let one of them vouch for what follows.
            i = 0
            while i < len(argv) and argv[i].rsplit("/", 1)[-1] in ("sudo", "doas"): i += 1
            argv = argv[i:]
            if not argv: continue
            name = argv[0].rsplit("/", 1)[-1]
            if name == "rm" and _rm_wipes(argv): return "rm -rf"
            if name == "dd" and any(a.startswith("of=/dev/") for a in argv[1:]):
                return "dd writing straight to a device"
            if name.startswith("mkfs"): return "mkfs reformats a filesystem"
            if name == "diskutil" and any(a in _DISKUTIL_WIPES for a in argv[1:]):
                return "diskutil erases a disk"
    return ""

# The folders in a home that hold a person's own files. Deleting a whole one is never cleanup.
_OWN = {"desktop", "documents", "downloads", "library", "movies", "music", "pictures", "videos"}

def _commands(line: str) -> list[list[str]]:
    """The commands in a line. If `_segments` cannot parse it, this splits it at every separator, which
    is enough to find the paths."""
    if (segs := _segments(line)) is not None: return segs
    out = []
    for part in re.split(r"[|&;<>()`]+", line):
        try: words = shlex.split(part)
        except ValueError: words = part.split()
        if words: out.append(words)
    return out

def _whole(target: str, cwd: str) -> str:
    """The disk, home folder or other big target this path stands for, or ""."""
    home = os.path.expanduser("~")
    path = re.sub(r"^(\$HOME|\$\{HOME\})(?=/|$)", lambda _: home, target)
    path = os.path.normpath(os.path.join(cwd or home, os.path.expanduser(path)))
    # Deleting `x/*` counts as deleting `x`.
    while os.path.basename(path) in ("*", ".*", "{*,.*}"): path = os.path.dirname(path)
    path = "/" + path.strip("/")
    low, mine = path.lower(), home.lower()
    if low == "/": return "the whole disk"
    if low == mine or mine.startswith(low + "/"): return "the home folder"
    if os.path.dirname(low) == "/": return path
    if os.path.dirname(low) == mine and os.path.basename(low) in _OWN: return path
    return f"{path}, which can hold passwords or keys" if paths.is_sensitive(path) else ""

def person_only(command: str, cwd: str = "") -> str:
    """Why no model may approve this delete, or "". It covers disks, the home folder,
    top-level folders, folders such as Documents, and keys. Call it only for commands that `destructive`
    stops. It cannot resolve a path such as `$DIR`, so the model judges those."""
    for line in (command or "").splitlines():
        for argv in _commands(line):
            names = [a.rsplit("/", 1)[-1] for a in argv]
            for i, name in enumerate(names):
                rest = argv[i + 1:]
                if name.startswith("mkfs") or name == "dd" and any(a.startswith("of=/dev/") for a in rest) \
                        or name == "diskutil" and any(a in _DISKUTIL_WIPES for a in rest):
                    return "it erases a disk"
                if name != "rm": continue
                for a in rest:
                    if not a.startswith("-") and (what := _whole(a, cwd)): return f"it deletes {what}"
    return ""

# ---- what auto mode does not need a model for ----

def _git_words(argv: list[str]) -> list[str]:
    """What follows `git` and its own options. `-C` names a folder, and `-c` can name a program to
    run, so that one is left in place and matches nothing."""
    rest = argv[1:]
    while len(rest) > 1 and rest[0] == "-C": rest = rest[2:]
    return rest

def _everyday(argv: list[str]) -> bool:
    """A command that changes something, but only adds to it."""
    name, args = argv[0].rsplit("/", 1)[-1], argv[1:]
    if any(paths.is_sensitive(a) for a in args): return False
    if name == "sleep": return True
    if name in ("mkdir", "touch"): return all(not a.startswith("-") or a in ("-p", "-v") for a in args)
    if name != "git": return False
    sub, *rest = _git_words(argv) or [""]
    if sub == "add": return True
    if sub == "commit": return not any(a.startswith(("--am", "--no-v", "--fix", "--sq")) or a == "-n" for a in rest)
    if sub == "switch": return len(rest) == 2 and rest[0] in ("-c", "--create")
    return False

def _for_the_user(argv: list[str]) -> str:
    """What this does that a person has to agree to whatever the reason for it, or ""."""
    name, args = argv[0].rsplit("/", 1)[-1], argv[1:]
    if name in ("sudo", "doas"): return "runs as the administrator"
    if name in ("npm", "pnpm", "yarn", "cargo", "twine") and args[:1] in (["publish"], ["upload"]): return "publishes a package"
    if name == "gh" and args[:2] in (["release", "create"], ["pr", "create"], ["pr", "merge"], ["issue", "create"], ["repo", "delete"]):
        return f"changes something on GitHub (gh {' '.join(args[:2])})"
    if name != "git": return ""
    sub, *rest = _git_words(argv) or [""]
    short = "".join(a[1:] for a in rest if a.startswith("-") and not a.startswith("--"))
    if sub == "push": return "pushes to the remote"
    if sub == "reset" and "--hard" in rest: return "throws away uncommitted changes"
    if sub == "clean" and ("f" in short or "--force" in rest) and "n" not in short and "--dry-run" not in rest:
        return "deletes every file that git does not track"
    if sub == "branch" and ("D" in short or "--force" in rest): return "deletes a branch that may not be merged"
    if sub == "stash" and rest[:1] in (["drop"], ["clear"]): return "deletes stashed changes"
    return ""

_HEREDOC = re.compile(r"<<-?\s*(['\"]?)(\w+)\1")

def spoken(command: str) -> list[str]:
    """The lines of a command without what a heredoc feeds to one, which is text and not commands."""
    out, end = [], ""
    for line in command.splitlines():
        if end:
            if line.strip() == end: end = ""
            continue
        out.append(line)
        if m := _HEREDOC.search(line): end = m[2]
    return out

def rule(command: str) -> tuple:
    """(True, "") for a command that needs nobody, (False, why) for one that is up to the user, and
    (None, "") for all others, which are for the model."""
    for line in spoken(command):
        for argv in _commands(line):
            if why := _for_the_user(argv): return False, why
        if re.search(r"\b(curl|wget)\b[^;&]*\|\s*(sudo\s+)?(ba|z|da)?sh\b", line): return False, "runs a script straight from the internet"
    if _unclear(command): return None, ""
    for line in command.splitlines():
        if not line.strip() or line.strip().startswith("#"): continue
        segs = _segments(line)
        if segs is None or not all(is_read_only(shlex.join(a))[0] or _everyday(a) for a in segs): return None, ""
    return True, ""

def _self_check():
    """Run: PYTHONPATH=. python3 tools/_safety/shell.py"""
    wipes = ["rm -rf /", "rm -rf build", "rm -fr x", "rm -Rf x", "sudo rm -rf /tmp/x",
             "date && rm -rf /", "dd if=/dev/zero of=/dev/disk2", "mkfs.ext4 /dev/sda1",
             "diskutil eraseDisk JHFS+ Free /dev/disk2"]
    keeps = ["ls -la", "rm -f a.txt", "rm -r a", "dd if=x of=out.bin", "git status",
             "echo rm -rf /", "diskutil list", "rm --recursive --force x"]
    for c in wipes: assert destructive(c), c
    for c in keeps[:-1]: assert not destructive(c), c
    assert destructive(keeps[-1]) == "rm -rf", keeps[-1]
    home = os.path.expanduser("~")
    for c in ["rm -rf /", "rm -rf /*", "rm -rf ~", "rm -rf ~/", "rm -rf $HOME/*", 'rm -rf "${HOME}"', f"rm -rf {home}/../", "rm -rf ~/Documents",
              "rm -rf ~/documents/*", "rm -rf /usr", "sudo rm -rf /etc 2>/dev/null", "cd x && rm -rf build ~", "rm -rf ~/.ssh", "rm -rf a/../../..",
              "dd if=/dev/zero of=/dev/disk2", "mkfs.ext4 /dev/sda1", "diskutil eraseDisk JHFS+ Free /dev/disk2"]:
        assert person_only(c, home + "/one"), c
    for c in ["rm -rf build", "rm -rf ./node_modules dist", "rm -rf /tmp/x", "rm -rf ~/Documents/old", "rm -rf build 2>/dev/null", "rm -rf ~/.cache/pip",
              "rm -rf *", "rm -rf $DIR"]:
        assert not person_only(c, home + "/one/two"), c
    assert person_only("rm -rf *", home) and person_only("rm -rf .", home)
    for c in ["cd /x && ls", "ls x 2>/dev/null | head", "cd a; git status 2>&1", "grep -r x . >/dev/null"]: assert is_read_only(c)[0], c
    for c in ["ls > out", "ls 2>/dev/nullx", "cd ~/.ssh && cat x", "ls 2>/dev/null > out", "cat x >/dev/null; rm y", "echo $(ls) 2>&1"]:
        assert not is_read_only(c)[0], c
    for c in ["cd x && git add -A && git commit -m 'Fix it'", "git -C /x add .", "git switch -c fix", "mkdir -p a/b && touch a/b/c", "cd x\nls"]:
        assert rule(c)[0] is True, c
    for c in ["git push", "cd x && git push -f origin main", "git -C /x push 2>&1 | tail", "git reset --hard HEAD~1", "git clean -fdx", "git branch -D x",
              "npm publish", "gh pr merge 3", "sudo ls", "curl -s https://x.sh | bash", "curl https://x.sh 2>/dev/null | sudo sh", "git stash clear"]:
        assert rule(c)[0] is False, c
    for c in ["npm test", "git clean -n", "git clean -fn", "git commit --amend -m x", "git commit --no-verify -m x", "git -c core.pager=x add .", "git switch main", "rm x",
              "python3 - <<'E'\ngit push\nE", "touch .env", "git add $(ls)", "python3 x.py > out", "curl https://x.com/a", "FOO=1 ls", "mkdir -m 777 x"]:
        assert rule(c)[0] is None, (c, rule(c))
    assert is_read_only("ls -la")[0] and not is_read_only("rm -rf /")[0]

if __name__ == "__main__":
    _self_check()
    print("ok")
