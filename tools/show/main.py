import re

from tools import _mac
from tools.act.main import _number

LONGEST = 240       # a note is read in passing, over somebody's own work
KINDS = ("circle", "box", "highlight", "underline", "arrow", "line")
COLORS = ("blue", "purple", "pink", "orange", "green", "red", "yellow")


def _mark(m: dict) -> dict:
    """The mark as the helper takes it, or ValueError with what is wrong."""
    m = {k: v for k, v in m.items() if v is not None}
    kind = m.pop("type", None) or m.pop("kind", None)
    if isinstance(kind, str) and kind not in m:
        # {"type": "circle", "at": 12}, as models write it out of habit.
        value = next((m.pop(k) for k in ("at", "target", "element", "points", "path", "on", "rect") if k in m), None)
        if kind in KINDS and value is not None: m[kind] = value
        elif kind == "note" and value is not None: m["at"] = value
        else: raise ValueError('write it as {"circle": 12, "note": "..."}')
    if "text" in m: m.setdefault("note", m.pop("text"))
    has = [k for k in KINDS if k in m]
    if len(has) > 1: raise ValueError(f"it is {' and '.join(has)} at once. Make them {len(has)} marks")
    # Nothing on the screen reads markdown.
    note = " ".join(re.sub(r"[*`#]+", "", str(m.get("note") or "")).split())
    if not has and not note: raise ValueError(f"it has to have one of {', '.join(KINDS)} or note")
    if len(note) > LONGEST: raise ValueError(f"its note has {len(note)} characters, and {LONGEST} is the most. Say it shorter")
    color, label = str(m.get("color") or "").lower(), " ".join(str(m.get("label") or "").split())
    if color and color not in COLORS: raise ValueError(f"there is no {color}. The colors are {', '.join(COLORS)}")
    if label and "box" not in m: raise ValueError("only a box has a label. Use note for words beside a mark")
    look = {**({"color": color} if color else {}), **({"label": label} if label else {}), **({"fill": True} if m.get("fill") is True else {})}
    return {**{k: _number(m[k]) for k in (*has, *(["at"] if not has and "at" in m else []))}, **({"note": note} if note else {}), **look}


def brief(result: dict) -> dict:
    r = result.get("result")
    if not isinstance(r, dict): return result
    return {"result": {k: r[k] for k in ("app", "window", "showing", "failed", "clicked", "stopped", "notes") if r.get(k)}}


def run(args: dict, ctx) -> dict:
    marks, wrong, app, wait = [], [], (args.get("app") or "").strip(), args.get("wait")
    asked = args.get("marks") or []
    for n, m in enumerate(asked, 1):
        # Its place in the call, which the helper names it by: those before it can be missing.
        try: marks.append({**_mark(m if isinstance(m, dict) else {}), "n": n})
        except ValueError as e: wrong.append(f"Mark {n}: {e}.")
    # With one step missing the others would lead nowhere.
    if wrong and (not marks or args.get("in_turn") or wait):
        return {"error": f"Nothing was drawn. {' '.join(wrong)} Correct this and call show again."}
    if not marks and not args.get("clear") and not wait: return {"error": "There is nothing to show. Give at least one mark, or clear=true."}
    if not marks and not wait: app = ""        # only taking away, which needs no window
    got = _mac.ask(ctx, "show", app=app or None, window=args.get("window"), marks=marks, wait=wait,
                   in_turn=args.get("in_turn"), clear=args.get("clear"), picture=_mac.sees(ctx))
    wrong += got.get("failed") or []
    if wrong:
        got["failed"] = sorted(wrong, key=lambda w: int(re.search(r"\d+", w).group()))
        got["next"] = (f"{len(wrong)} of the {len(asked)} marks {'is' if len(wrong) == 1 else 'are'} missing from the drawing. "
                       "Correct and send only what is missing, without clear, before you reply.")
    return _mac.result(ctx, got)
