import re

from tools import _mac
from tools.act.main import _number

LONGEST = 240       # a note is read in passing, over somebody's own work
KINDS = ("circle", "arrow", "line")


def _mark(m: dict) -> dict:
    """The mark as the helper takes it, or ValueError with what is wrong."""
    m = {k: v for k, v in m.items() if v is not None}
    kind = m.pop("type", None) or m.pop("kind", None)
    if isinstance(kind, str) and kind not in m:
        # {"type": "circle", "at": 12}, as models write it out of habit.
        value = next((m.pop(k) for k in ("at", "target", "element", "points", "path", "on") if k in m), None)
        if kind in KINDS and value is not None: m[kind] = value
        elif kind == "note" and value is not None: m["at"] = value
        else: raise ValueError('write it as {"circle": 12, "note": "..."}')
    if "text" in m: m.setdefault("note", m.pop("text"))
    has = [k for k in KINDS if k in m]
    if len(has) > 1: raise ValueError(f"it is {' and '.join(has)} at once. Make them {len(has)} marks")
    # Nothing on the screen reads markdown.
    note = " ".join(re.sub(r"[*`#]+", "", str(m.get("note") or "")).split())
    if not has and not note: raise ValueError("it has to have one of circle, arrow, line or note")
    if len(note) > LONGEST: raise ValueError(f"its note has {len(note)} characters, and {LONGEST} is the most. Say it shorter")
    return {**{k: _number(m[k]) for k in (*has, *(["at"] if not has and "at" in m else []))}, **({"note": note} if note else {})}


def brief(result: dict) -> dict:
    r = result.get("result")
    if not isinstance(r, dict): return result
    return {"result": {k: r[k] for k in ("app", "window", "showing", "clicked", "stopped", "notes") if r.get(k)}}


def run(args: dict, ctx) -> dict:
    marks, app, wait = [], (args.get("app") or "").strip(), args.get("wait")
    for n, m in enumerate(args.get("marks") or [], 1):
        try: marks.append(_mark(m if isinstance(m, dict) else {}))
        except ValueError as e: return {"error": f"Mark {n} is not clear: {e}. Nothing was drawn."}
    if not marks and not args.get("clear") and not wait: return {"error": "There is nothing to show. Give at least one mark, or clear=true."}
    if not marks and not wait: app = ""        # only taking away, which needs no window
    return _mac.result(ctx, _mac.ask(ctx, "show", app=app or None, window=args.get("window"), marks=marks, wait=wait,
                                     in_turn=args.get("in_turn"), clear=args.get("clear"), picture=_mac.sees(ctx)))
