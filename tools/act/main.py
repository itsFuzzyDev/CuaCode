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


# What a step can be, and the other words models have for it.
DOES = ("click", "text", "key", "menu", "scroll", "drag", "until", "until_gone", "wait")
_ALSO = {**{d: d for d in DOES}, "type": "text", "type_text": "text", "input": "text", "write": "text", "fill": "text",
         "left_click": "click", "double_click": "click", "right_click": "click", "tap": "click",
         "press": "key", "press_key": "key", "keypress": "key", "shortcut": "key", "hotkey": "key", "sleep": "wait"}
_VALUE = ("value", "content", "string", "words", "target", "element", "keys", "path", "to", "ms")


def _step(s: dict) -> dict:
    """The step as the helper takes it, or ValueError with what is wrong.

    In most other tools `type` is what kind of step it is, so models write {"type": "text",
    "text": "hello"}, and that typed the word text into somebody's document."""
    s = dict(s)
    for name in ("type", "action", "kind"):
        said = s.pop(name, None)
        if not isinstance(said, str): continue
        kind = _ALSO.get(said.strip().lower().replace(" ", "_").replace("-", "_"))
        has = [d for d in DOES if d in s]
        if kind and not has:
            value = next((s.pop(v) for v in _VALUE if v in s), None)
            if value is None: raise ValueError(f'it does not say {"what to type" if kind == "text" else "what to " + kind}. Write it as {{"{kind}": ...}}')
            s[kind] = value
        elif not kind and name == "type" and not has: s["text"] = said       # {"type": "hello"}, as it was written before
        elif not kind and name == "type": raise ValueError(f"it is two things at once, {has[0]} and typing. Make them two steps")
        if "double" in said.lower(): s.setdefault("count", 2)
        if "right" in said.lower() and kind == "click": s.setdefault("button", "right")
    has = [d for d in DOES if d in s]
    if not has: raise ValueError(f"it has to have one of {', '.join(DOES)}")
    if len(has) > 1: raise ValueError(f"it is {len(has)} things at once, {' and '.join(has)}. Make them {len(has)} steps")
    if "text" in s:
        if not isinstance(s["text"], str): s["text"] = str(s["text"])
        s["type"] = s.pop("text")
    return {k: _number(v) if k in ("click", "into", "scroll", "at", "drag") else v for k, v in s.items()}


def run(args: dict, ctx) -> dict:
    steps = []
    for n, s in enumerate(args["steps"], 1):
        try: steps.append(_step(s if isinstance(s, dict) else {}))
        except ValueError as e: return {"error": f"Step {n} is not clear: {e}. Nothing was done."}
    return _mac.result(ctx, _mac.ask(ctx, "act", app=args["app"], window=args.get("window"), steps=steps,
                                     picture=bool(args.get("picture", True)) and _mac.sees(ctx)))
