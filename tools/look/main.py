from tools import _mac

brief = _mac.brief


def run(args: dict, ctx) -> dict:
    if not (args.get("app") or "").strip():
        got = _mac.ask(ctx, "screen")
        got["notes"] = "This is the whole screen. To work in an app, look at it by name."
        return _mac.result(ctx, got)
    return _mac.result(ctx, _mac.ask(ctx, "look", app=args["app"], window=args.get("window"),
                                     zoom=args.get("zoom"), read=args.get("read"), picture=bool(args.get("picture", True)) and _mac.sees(ctx)))
