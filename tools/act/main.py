import json

from tools import _mac

brief = _mac.brief


def _number(v):
    """Models quote numbers, and a field that takes a number or a place has no one type for
    the schema to put that right by."""
    if isinstance(v, str):
        try: return _number(json.loads(v))
        except ValueError: return v
    if isinstance(v, float) and v.is_integer(): return int(v)
    return [_number(x) for x in v] if isinstance(v, list) else v


def run(args: dict, ctx) -> dict:
    steps = [{k: _number(v) if k in ("click", "into", "scroll", "at", "drag") else v for k, v in s.items()}
             for s in args["steps"] if isinstance(s, dict)]
    return _mac.result(ctx, _mac.ask(ctx, "act", app=args["app"], window=args.get("window"), steps=steps,
                                     picture=bool(args.get("picture", True)) and _mac.sees(ctx)))
