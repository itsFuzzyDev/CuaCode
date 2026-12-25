"""The `history` tool: one folded section, as a summary or as its records.

Two modes, and the order matters. `summary` is what a section is for: a topic,
when to read it, and the long version. `full` reads the archive the section was
cut from, a page at a time, and is worth it only for exact wording or to settle a
contradiction.
"""
import json
from pathlib import Path

from handler.agent import compact
from tools.loader import brief_body

PAGE = 40           # records a page, default and maximum
PAGE_CHARS = 60_000 # what a page may cost, whatever the record count says
TOOL_CHARS = 4_000  # a build log is not what anyone came for
ARGS_CHARS = 2_000

brief = brief_body("text")


def _cap(text: str, n: int) -> str:
    return text if len(text) <= n else text[:n] + f"\n[{len(text) - n:,} chars cut]"


def _say(rec: dict) -> str:
    """One record as text. A person's words verbatim, a tool result capped: the
    result can be a build log, and the page has a budget."""
    t = rec.get("t")
    if t == "user": return "USER: " + _cap(rec.get("text") or "", PAGE_CHARS)
    if t == "recall": return "NOTE: " + (rec.get("text") or "")
    if t == "peer": return "PEER: " + (rec.get("text") or "")
    if t == "assistant":
        out = ["AGENT: " + _cap(rec.get("content") or "", PAGE_CHARS)]
        for c in rec.get("calls") or []:
            out.append("  CALL %s %s" % (c.get("name"),
                                         _cap(json.dumps(c.get("args") or {}, default=str), ARGS_CHARS)))
        return "\n".join(x for x in out if x.strip())
    if t == "tool":
        res = rec.get("result")
        body = res if isinstance(res, str) else json.dumps(res, default=str)
        return "  RESULT %s: %s" % (rec.get("name"), _cap(body, TOOL_CHARS))
    if t == "compact": return "EARLIER NOTE AND INDEX:\n" + (rec.get("text") or "")
    return ""


def _page(span: list, off: int, room: int) -> list:
    """Records from `off`, up to `room` of them and PAGE_CHARS of text. At least
    one, so a page can never come back empty while records remain."""
    page, used = [], 0
    for rec in span[off:]:
        text = _say(rec)
        if page and (len(page) >= room or used + len(text) > PAGE_CHARS): break
        page.append(text)
        used += len(text)
    return page


def run(args: dict, ctx) -> dict:
    d = (ctx or {}).get("session_dir") if hasattr(ctx, "get") else getattr(ctx, "session_dir", None)
    if not d: return {"error": "this run has no session directory, so no compacted history"}
    data = compact.load_sections(d)
    try: sid = int(args.get("id"))
    except (TypeError, ValueError): return {"error": "id must be a section number from the index"}
    s = next((x for x in data["sections"] if x.get("id") == sid), None)
    if s is None:
        have = ", ".join(f"{x.get('id')} ({x.get('topic') or 'untitled'})"
                         for x in data["sections"]) or "none"
        return {"error": f"no section {sid}. This conversation has {have}"}

    if str(args.get("mode") or "summary") != "full":
        return {"id": sid, "topic": s.get("topic") or "", "use_when": s.get("use_when") or "",
                "short": s.get("short") or "", "long": s.get("long") or ""}

    path = Path(d) / str(s.get("archive") or "")
    try:
        rows = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
    except (OSError, ValueError):
        # The section exists and its archive does not: a fold that wrote the index
        # and then died before replacing the session, or a session moved by hand.
        return {"error": f"the archive {s.get('archive')} for section {sid} is not readable"}
    span = rows[int(s.get("start") or 0):int(s.get("end") or 0)]
    try: off = max(0, int(args.get("from") or 0))
    except (TypeError, ValueError): off = 0
    try: room = min(max(int(args.get("limit") or PAGE), 1), PAGE)
    except (TypeError, ValueError): room = PAGE
    page = _page(span, off, room)
    if not page:
        return {"error": f"from={off} is past the end: section {sid} has {len(span)} records"}
    last = off + len(page)
    more = f"continue with from={last}" if last < len(span) else "that is the end"
    return {"id": sid, "topic": s.get("topic") or "", "archive": s.get("archive"),
            "page": f"records {off + 1}-{last} of {len(span)}, {more}",
            "text": "\n\n".join(page)}
