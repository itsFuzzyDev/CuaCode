"""The child tool: other agents, in chats of their own. What runs them is `handler/children.py`."""
from handler.agent import ephemeral

# Seconds that `wait` waits. The task goes on after it.
WAIT = 45
# Said with every answer about a task that goes on, because a rule further up is easily forgotten.
GOES_ON = ("Its result comes to you by itself. Do not check on it, do not hurry it and do not sleep. Go on with other work, or say "
           "what is running and end your turn.")


def run(args: dict, ctx) -> dict:
    get = ctx.get if hasattr(ctx, "get") else lambda k: None
    # A workflow's agents share the tools of the chat, and the children are not theirs.
    if get("children") is None or ephemeral.depth() > 0:
        return {"error": "children can only be started by the main agent of a chat, in an app that shows them"}
    family = get("children")()
    try: got = _do(family, args, get("cancelled") or (lambda: False))
    except ValueError as e: return {"error": str(e)}
    return {**got, "note": GOES_ON} if got.get("state") in ("queued", "running", "waiting_user") else got


def _do(family, args: dict, stop) -> dict:
    action = args.get("action")
    if action == "spawn":
        about = {k: args[k] for k in ("provider", "model", "effort", "mode", "tools", "cwd") if args.get(k)}
        started = family.spawn(args.get("task"), args.get("title"), **about)
        return family.wait(started["task_id"], WAIT, stop) if args.get("wait") else started
    if action == "send": return family.message(args.get("child_id"), {"text": args.get("text") or "", "sender": "agent",
                                                                               "user_asked": args.get("user_asked") is True})
    if action == "status": return family.status(args.get("task_id"))
    if action == "list": return {"children": family.listed()}
    if action == "answer": return family.answer(args.get("task_id"), args.get("question_id"), args.get("answer"))
    if action == "cancel": return family.cancel(args.get("task_id"))
    raise ValueError(f"there is no action {action}")


def brief(result: dict) -> dict:
    """The row says what became of it. The result itself is in the child's own chat."""
    got = result.get("result")
    if not isinstance(got, dict): return result
    return {"result": {k: v for k, v in got.items() if k not in ("result", "children")}}
