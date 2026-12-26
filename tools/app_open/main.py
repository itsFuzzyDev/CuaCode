import json
import platform
from pathlib import Path

from tools import _window

MAC = platform.system() == "Darwin"

ON_A_MAC = """Opens an app and returns a first look at its window: a picture of it and a numbered list
of what is in it, ready for `act`. An app that is already open is not opened twice.

It opens behind the person's windows and stays there. Nothing is moved or resized, and what
they are typing in keeps the keyboard. Pass `open` to have it open a file or a web address."""


def describe(body: str) -> str: return ON_A_MAC if MAC else body


def schema() -> dict:
    out = json.loads((Path(__file__).parent / "InputSchema.json").read_text(encoding="utf-8"))
    if MAC: out["properties"]["open"] = {"type": "string", "description": "A file's path or a web address to open in the app"}
    return out


def brief(result: dict) -> dict:
    if not MAC: return result
    from tools import _mac
    return _mac.brief(result)


def run(args: dict, ctx) -> dict:
    app = args["app"]
    if MAC:
        from tools import _mac
        return _mac.result(ctx, _mac.ask(ctx, "open", app=app, open=args.get("open"), picture=_mac.sees(ctx)))
    m = _window.backend()

    # Park this session's own window, not whatever is frontmost: mid-run that is
    # usually the app being driven, and the two swap places. Raised here and now
    # so it is not left behind the app that is about to be opened; the app's own
    # snap below takes the front afterwards, and the keyboard with it.
    self_snapped, self_raised = _window.park_self(
        getattr(ctx, "self_identity", None), raise_it=_window.OS == "Windows")

    # Taken before the launch so anything it drags up (a helper process, a second
    # app it hands the request to) reads as new, not as always having been there.
    _window.baseline()

    handle = m.open_app(app)
    if not handle:
        return {"ok": True, "app": app, "snapped": False, "self_snapped": self_snapped,
                "note": "app opened but no window was detected in time; not snapped"}

    # The one snap that raises: the agent is about to drive this app, so it
    # has to end the call holding keyboard focus.
    app_snapped = m.snap_region(handle, *_window.APP_REGION, focus=True)
    if app_snapped:
        _window.remember(handle, app)
    # Accounted for now, so the next caller asking what is new does not park it again.
    _window.baseline()
    out = {"ok": True, "app": app, "snapped": app_snapped, "self_snapped": self_snapped}
    if self_raised:
        out["self_raised"] = True
    return out
