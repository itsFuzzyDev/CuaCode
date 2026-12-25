import difflib

from _common import DIFF_CAP

def unified(before: str, after: str, name: str) -> str:
    """What changed, handed back with the result.

    An edit that matched the wrong hunk, or landed at the wrong indentation, looks
    exactly like a successful one in an {"ok": true} until several calls later.
    Echoing the patch lets the model review its own edit in the same turn.
    """
    lines = list(difflib.unified_diff(before.splitlines(), after.splitlines(),
                                      fromfile=f"a/{name}", tofile=f"b/{name}",
                                      lineterm="", n=3))
    if len(lines) > DIFF_CAP:
        lines = lines[:DIFF_CAP] + [f"... {len(lines) - DIFF_CAP} more diff lines"]
    return "\n".join(lines)


def counts(before: str, after: str) -> dict:
    """How many lines came and went. Counted from the texts, not from the patch above:
    a long patch is cut, and a count of what was left would be a small lie."""
    ops = difflib.SequenceMatcher(None, before.splitlines(), after.splitlines()).get_opcodes()
    changed = [op for op in ops if op[0] != "equal"]
    return {"added": sum(j2 - j1 for _, _, _, j1, j2 in changed),
            "removed": sum(i2 - i1 for _, i1, i2, _, _ in changed)}
