"""What the context window is actually full of. Parts are measured in characters and scaled to the one
number the provider reported, so the shares are trustworthy where the absolute figures are not. Images are
counted rather than estimated, since an encoded screenshot would read as several windows' worth of characters.
Nothing here asks the provider, so /context costs no tokens.
"""
import json, re

from handler import faults, page as pages

# English prose lands near 4 characters per token, JSON and code a little under.
# The rate barely matters once the parts are scaled to a measured total.
CHARS_PER_TOKEN = 3.8

# What one image costs, near enough: anthropic bills roughly width*height/750, which for a
# screenshot capped at its long edge lands here. The count is reported beside it.
IMAGE_TOKENS = 1600

# Anything longer than this that looks like base64 is an image, not text: real
# prose does not run a thousand characters without a space.
BLOB_CHARS = 1000

_B64 = set("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/=-_")


def tokens_for_chars(n: int) -> int:
    return max(1, round(n / CHARS_PER_TOKEN)) if n else 0


def tokens(value) -> int:
    """An estimate for one string, or for anything JSON-shaped."""
    if not value: return 0
    if not isinstance(value, str): value = json.dumps(value, default=str)
    return tokens_for_chars(len(value))


def rate_fields(chunk: dict) -> dict:
    """A live rate, mid-round. Estimated, and says so in every field it sets. The phase is carried too: a
    hundred tokens a second while thinking is a model racing through a thought nobody will read, and the
    same number while answering is the answer arriving.
    """
    out = {"phase": chunk.get("phase", ""), "tps_est": True}
    tps = chunk.get("tps") or 0
    if tps: out["tps"] = tps
    if chunk.get("phase") == "thinking":
        # Priced while it is still being written, so the thinking row stops being
        # the one part of a long wait with no number against it.
        out["thinking_tokens"], out["thinking_est"] = chunk.get("tokens", 0), True
        if tps: out["think_tps"] = tps
    else:
        # The round so far is both halves: a count that dropped the thought when the
        # answer began would run backwards.
        if n := chunk.get("thought"): out["thinking_tokens"], out["thinking_est"] = n, True
        if n := chunk.get("tokens"): out["reply_tokens"], out["reply_est"] = n, True
        if tps: out["reply_tps"] = tps
    return out


def _rate_of(tokens: int, secs: float) -> float:
    """Tokens per second, or 0 for a span too short to divide by honestly."""
    return round(tokens / secs, 1) if tokens and secs >= 0.2 else 0.0


def turn_fields(chunk: dict) -> dict:
    """What the round that just generated cost, phase by phase. Thinking is reported where the provider
    reports it (only the openai dialect breaks reasoning out) and estimated from the text otherwise, marked as
    such: anthropic bills thinking inside output_tokens and never itemises it. The reply is the rest of the round.
    """
    usage = chunk.get("usage") or {}
    out, secs = {}, chunk.get("secs") or 0
    if n := usage.get("input"): out["in_tokens"] = n
    # Part of the prompt above, billed cheaper. Reported separately rather than subtracted:
    # it is the same window, and a total that hid it would read as a smaller conversation.
    if n := usage.get("cached"): out["cached_tokens"] = n
    total = usage.get("output") or 0
    if total: out["out_tokens"] = total

    think_chars, reply_chars = chunk.get("thinking_chars") or 0, chunk.get("reply_chars") or 0
    if (n := usage.get("reasoning")) is not None:
        think = n
    elif total and (think_chars or reply_chars):
        # The provider bills one number for the whole reply, so the split follows where the
        # characters went: estimating each half separately once put 147 think in a 141 reply.
        think = round(total * think_chars / (think_chars + reply_chars))
        out["thinking_est"] = True
    else:
        think = tokens_for_chars(think_chars)
        if think: out["thinking_est"] = True
    if total: think = min(think, total)
    if think: out["thinking_tokens"] = think

    if total:
        out["reply_tokens"] = total - think
        if out.get("thinking_est"): out["reply_est"] = True
    elif reply_chars:
        out["reply_tokens"] = tokens_for_chars(reply_chars)
        out["reply_est"] = True

    if r := _rate_of(think, chunk.get("thinking_secs") or 0): out["think_tps"] = r
    if r := _rate_of(out.get("reply_tokens", 0), chunk.get("reply_secs") or 0): out["reply_tps"] = r
    if r := _rate_of(total, secs):
        out["tps"], out["gen_secs"] = r, secs
    # Measured now, whatever was estimated a moment ago: the tilde on screen is how anyone
    # tells a guess from a count, and a measured rate still marked as a guess lies.
    out["tps_est"] = False
    for key in ("thinking_secs", "reply_secs"):
        if chunk.get(key): out[key] = chunk[key]
    return out


def _is_blob(s: str) -> bool:
    if len(s) < BLOB_CHARS: return False
    if s.startswith("data:image"): return True
    head = s[:256]
    return all(c in _B64 for c in head)


def strip_images(value):
    """The same structure with encoded images taken out, and how many there were. Their bytes are worthless
    to a character count and ruinous to it, so they go before anything is measured and are charged separately.
    """
    if isinstance(value, str):
        return ("", 1) if _is_blob(value) else (value, 0)
    if isinstance(value, dict):
        out, n = {}, 0
        for k, v in value.items():
            clean, found = strip_images(v)
            out[k], n = clean, n + found
        return out, n
    if isinstance(value, (list, tuple)):
        out, n = [], 0
        for v in value:
            clean, found = strip_images(v)
            out.append(clean)
            n += found
        return out, n
    return value, 0


def _count(fn) -> int:
    """A count from an integration, or zero: a missing number is a missing row, not an error
    worth failing the readout over."""
    try: return int(fn())
    except Exception as e:
        # The row is missing from the readout, which is honest; why it is missing
        # is the thing a person cannot see anywhere else.
        faults.note(f"a {getattr(fn, '__name__', 'count')} for /context", e,
                    "its row is missing from the readout")
        return 0


def _counts(cwd: str, app: str) -> dict:
    from integrations.mcp import loader as mcp
    from integrations.memory import loader as memory
    from integrations.skills import loader as skills
    from integrations.subagents import loader as subagents

    return {
        # scope="model": what the window holds is the skill tool's index, and a
        # skill the user alone may invoke is not in it.
        "skills": _count(lambda: len(skills.load_skills(scope="model"))),
        "memory": _count(lambda: len(memory.in_scope(path=cwd, apps=[app] if app else None))),
        "mcp": _count(lambda: len(mcp.load_servers())),
        "subagents": _count(lambda: len(subagents.load_agents())),
    }


# Tools carrying an index of something loaded on demand: the skills on disk, the memories
# in scope, the MCP servers registered. Priced as their own rows, not folded into tools.
SIDECARS = {"skill": "skills", "memory": "memory", "mcp": "mcp"}

LABELS = {
    "system": "System prompt",
    "instructions": "Your instructions",
    "environment": "Environment",
    "tools": "Tools",
    "skills": "Skills",
    "skills_on": "Always-on skills",
    "memory": "Memory",
    "mcp": "MCP servers",
    "messages": "Messages",
    "images": "Images",
}


def _tool_parts(provider_name: str, vision: bool) -> tuple[dict, list, int]:
    """Every offered tool's schema, priced one at a time, so the sidecars can be pulled back
    out of the total and a toolbox that has grown to a fifth of the window is visible per row."""
    from tools.loader import registry, visible
    from tools._parser.ToProvider import to_provider

    reg = {k: t for k, t in visible(registry(), vision).items() if t.active}
    per, rows = {}, []
    for name, t in sorted(reg.items()):
        n = tokens(to_provider({name: t}, provider_name))
        per[name] = n
        rows.append({"name": t.name, "tokens": n})
    return per, rows, len(reg)


def last_measured(records: list) -> dict:
    """What the window held at the last round the provider billed, or nothing when a
    compaction has happened since: that figure is about a chat that is gone."""
    compacted = max((r.get("ts") or "" for r in records if r.get("t") == "compact"), default="")
    for r in reversed(records):
        if r.get("t") == "assistant" and (u := r.get("u")):
            if (r.get("ts") or "") < compacted: return {}
            return {"input": u.get("in") or 0, "output": u.get("out") or 0}
    return {}


def how_full(records: list) -> dict:
    """The same for a screen. Until a compacted chat has its next reply this is the size the
    compaction came to, which is an estimate and says so with `guess`."""
    if was := last_measured(records): return was
    did = next((r.get("shown") or {} for r in reversed(records) if r.get("t") == "compact"), {})
    return {"input": did["now"], "output": 0, "guess": True} if did.get("now") else {}


def size(sess, messages: list, ctx=None) -> dict:
    """How full the context is before a compaction, for shrunk()."""
    from handler import config
    was = last_measured(sess.records())
    rep = report(sess, config.settings(), ctx, messages=messages,
                 last={"input": was.get("input"), "out_tokens": was.get("output")})
    return {"used": rep["used"], "window": rep["window"], "guess": not rep["calibrated"], "raw": _raw(messages),
            "chat": sum(p["tokens"] for p in rep["parts"] if p["key"] in ("messages", "images"))}


def shrunk(was: dict, messages: list) -> dict:
    """`used` before a compaction and `now` after it, of `window`. Only the messages shrink.
    The prompt and the tools stay the same size."""
    gone = was["chat"] * (1 - _raw(messages) / max(was["raw"], 1))
    return {"used": was["used"], "now": max(round(was["used"] - gone), 0), "window": was["window"],
            "guess": was["guess"]}


def _raw(messages: list) -> int:
    clean, images = strip_images(messages)
    return tokens(clean) + images * IMAGE_TOKENS


def report(sess, settings: dict, ctx=None, messages: list = None, last: dict = None) -> dict:
    """The whole readout, as one reply. measured is the prompt size the provider last charged for: with one,
    the estimates are scaled to it and the categories add up to something real; without one they are estimates
    alone and say so.
    """
    from handler import config, environment
    from handler.agent import providers
    from integrations.instructions import loader as instructions
    from integrations.skills import loader as skills_mod

    ctx = ctx or {}
    provider = settings.get("provider") or ""
    model = settings.get("model") or ""
    p = providers.get(provider)
    vision = settings.get("vision", getattr(p, "vision", True))

    per_tool, tool_rows, tool_count = _tool_parts(p.name, vision)
    sidecar = {key: per_tool.get(name, 0) for name, key in SIDECARS.items()}
    tools_left = sum(n for name, n in per_tool.items() if name not in SIDECARS)

    history = messages if messages is not None else sess.messages()
    clean, images = strip_images(history)

    parts = [
        {"key": "system", "tokens": tokens(sess.system)},
        # The user's own AGENTS.md, priced apart from the prompt it is appended to, since a
        # file quietly grown to a tenth of the window is what this readout is for.
        {"key": "instructions", "tokens": tokens(instructions.user_block())},
        # Always-on skills, whole bodies rather than an index entry, and its own row: one
        # line of frontmatter can make this category arbitrarily expensive.
        {"key": "skills_on", "tokens": tokens(skills_mod.always_block())},
        {"key": "environment", "tokens": tokens(environment.block(ctx, settings, sess))},
        {"key": "tools", "tokens": tools_left, "count": tool_count - len(sidecar)},
        {"key": "skills", "tokens": sidecar["skills"]},
        {"key": "memory", "tokens": sidecar["memory"]},
        {"key": "mcp", "tokens": sidecar["mcp"]},
        {"key": "messages", "tokens": tokens(clean), "count": len(history)},
        # Charged flat and never scaled with the rest: the character count
        # everything else derives from is meaningless for it.
        {"key": "images", "tokens": images * IMAGE_TOKENS, "count": images, "flat": True},
    ]

    # The prompt and what came back for it, which is the history now: the same sum the figure
    # under the message is, so the two agree.
    measured = int((last or {}).get("input") or 0)
    if measured: measured += int((last or {}).get("out_tokens") or 0)
    estimate = sum(part["tokens"] for part in parts)
    scaled = _calibrate(parts, measured, estimate)

    counts = _counts(str(ctx.get("cwd") or ""), str(ctx.get("frontmost_app") or ""))
    used = sum(part["tokens"] for part in parts)
    window = config.context_window(provider, model)

    for part in parts:
        part["label"] = LABELS.get(part["key"], part["key"])

    return {
        "provider": provider, "model": model, "window": window,
        "used": used, "free": max(window - used, 0) if window else 0,
        # What was estimated and what was charged, both said out loud: a readout
        # that quietly presented one as the other would be the misleading kind.
        "measured": measured, "estimated": estimate, "calibrated": scaled,
        "chat": _shares(chat_parts(clean), next(p["tokens"] for p in parts if p["key"] == "messages")),
        "biggest": biggest(clean, next(p["tokens"] for p in parts if p["key"] == "messages")),
        "parts": [part for part in parts if part["tokens"] > 0 or part["key"] == "messages"],
        "sections": [
            {"key": "tools", "count": tool_count, "noun": "tool", "tokens": tools_left + sum(sidecar.values())},
            {"key": "skills", "count": counts["skills"], "noun": "skill", "tokens": sidecar["skills"],
             "hint": "read when needed"},
            {"key": "memory", "count": counts["memory"], "noun": "memory", "tokens": sidecar["memory"],
             "hint": "read when needed"},
            {"key": "mcp", "count": counts["mcp"], "noun": "server", "tokens": sidecar["mcp"],
             "hint": "started when needed"},
            {"key": "subagents", "count": counts["subagents"], "noun": "subagent", "tokens": 0,
             "hint": "each uses its own context"},
        ],
        "tools": tool_rows,
        "last": dict(last or {}),
    }


# Blocks the runtime writes into a user message, which are not the person's words.
_NOTES = re.compile(r"<(recall-memories|recall-sessions|project_docs|background_jobs|todo_status|interrupted"
                    r"|connection_lost|skill|peer_message|child_update|child_question|computer_use|subagents|subagents_running|subagent_settings)\b.*?</\1>", re.S)
_SUMMARY = re.compile(r"<compacted>.*?</compacted>", re.S)

# What came back from a tool, said as what it is. Any other tool goes by its name.
RESULTS = {"file": "Files it read and changed", "shell": "Command output", "WebFetch": "Web pages",
           "WebSearch": "Web searches", "memory": "Memories it opened", "todo": "To-do list",
           "child": "Results from subagents", "agent": "Subagent answers", "skill": "Skills it opened", "history": "Older parts it reopened",
           "mcp": "MCP results", "background": "Background command output",
           "describe_image": "Image descriptions"}


def chat_parts(messages: list) -> dict:
    """What the messages are made of, by label, in estimated tokens. Read off the provider's
    own shapes, since what a provider is not sent back is not in the context."""
    out, called = {}, {}

    def add(label, value):
        if n := tokens(value): out[label] = out.get(label, 0) + n

    def spoken(text):
        text = text or ""
        for m in _SUMMARY.findall(text): add("Summary of older messages", m)
        text = _SUMMARY.sub("", text)
        for m in _NOTES.finditer(text): add("Notes and skills added for it", m.group(0))
        add("Your messages", _NOTES.sub("", text).strip())

    def result(id_, value, name=""):
        name = called.get(id_) or name or "tool"
        add(RESULTS.get(name, f"Results from {name}"), value)

    for m in messages or []:
        role, content = m.get("role"), m.get("content")
        blocks = content if isinstance(content, list) else [{"type": "text", "text": content or ""}]
        if role == "tool":
            result(m.get("tool_call_id"), content, m.get("name") or m.get("tool_name") or "")
            continue
        for b in blocks:
            if not isinstance(b, dict): continue
            kind = b.get("type")
            if kind == "tool_result": result(b.get("tool_use_id"), b.get("content"))
            elif kind == "tool_use":
                called[b.get("id")] = b.get("name", "")
                add("Commands and edits it wrote", b.get("input"))
            elif kind in ("thinking", "redacted_thinking"): add("Thinking", b.get("thinking") or b.get("data"))
            elif kind == "text" and role == "assistant": add("Replies", b.get("text"))
            elif kind == "text": spoken(b.get("text"))
        if role != "assistant": continue
        for key in ("reasoning", "reasoning_content", "thinking"):
            if isinstance(m.get(key), str): add("Thinking", m[key])
        for c in m.get("tool_calls") or []:
            fn = c.get("function") or {}
            called[c.get("id")] = fn.get("name", "")
            add("Commands and edits it wrote", fn.get("arguments"))
    return out


def _about(name: str, args) -> str:
    """What one call was on, short enough for a row: a file, a command, a page."""
    if isinstance(args, str):
        try: args = json.loads(args)
        except ValueError: args = {}
    args = args if isinstance(args, dict) else {}
    if path := args.get("path"): return "/".join(str(path).rstrip("/").split("/")[-2:])
    said = args.get("command") or args.get("url") or args.get("query") or args.get("title") or args.get("skill") or args.get("tool")
    said = " ".join(str(said or name or "tool").split()).removeprefix("https://")
    return said if len(said) <= 40 else said[:39] + "\u2026"


def biggest(messages: list, whole: int) -> list:
    """What takes the most of the chat, one file or command at a time: what was asked and what
    came back, for every time it was. Scaled as the parts of the chat are."""
    calls, sums = {}, {}

    def add(label, value, times=0):
        n, seen = sums.get(label, (0, 0))
        sums[label] = (n + tokens(value), seen + times)

    def call(id_, name, args):
        calls[id_] = _about(name, args)
        add(calls[id_], args, 1)

    for m in messages or []:
        if m.get("role") == "tool" and m.get("tool_call_id") in calls: add(calls[m["tool_call_id"]], m.get("content"))
        for b in m["content"] if isinstance(m.get("content"), list) else []:
            if not isinstance(b, dict): continue
            if b.get("type") == "tool_use": call(b.get("id"), b.get("name"), b.get("input"))
            elif b.get("type") == "tool_result" and b.get("tool_use_id") in calls: add(calls[b["tool_use_id"]], b.get("content"))
        for c in m.get("tool_calls") or []:
            call(c.get("id"), (c.get("function") or {}).get("name"), (c.get("function") or {}).get("arguments"))
    total = sum(chat_parts(messages).values()) or 1
    top = sorted(sums.items(), key=lambda kv: -kv[1][0])[:5]
    return [{"label": k, "tokens": round(n * whole / total), "times": times} for k, (n, times) in top]


def _shares(parts: dict, whole: int) -> list:
    """The parts scaled to add up to what the messages were counted at, largest first."""
    total = sum(parts.values())
    if not total: return []
    return [{"label": k, "tokens": round(n * whole / total)} for k, n in sorted(parts.items(), key=lambda kv: -kv[1])]


# What a chat is made of, in few enough kinds to tell apart, each in the colour the chat
# itself gives that work. Results of any other tool are one kind together.
KINDS = {
    "Files": ("read", ("Files it read and changed",)),
    "Command output": ("run", ("Command output", "Background command output")),
    "Thinking": ("think", ("Thinking",)),
    "Messages": ("chat", ("Your messages", "Replies", "Summary of older messages", "Notes and skills added for it")),
    "Commands and edits": ("edit", ("Commands and edits it wrote",)),
}
OTHER = ("Other tools", "quiet")

# The most rows of what every message carries. What is under them is one row together.
SETUP = 5


def page(rep: dict, compact_at: int = 0, cache: str = "") -> list:
    """The report as a page: whether there is room, then what is taking it. The chat and the
    setup are apart, because only one of them shrinks. `cache` is a sentence about the cache."""
    from handler.usage import amount
    used, window = rep["used"], rep["window"]
    kind_of = {label: (kind, tone) for kind, (tone, labels) in KINDS.items() for label in labels}
    sums, setup = {}, []
    for c in rep["chat"]:
        kind = kind_of.get(c["label"], OTHER)
        sums[kind] = sums.get(kind, 0) + c["tokens"]
    for p in rep["parts"]:
        if p["key"] == "images": sums["Images", "look"] = p["tokens"]
        elif p["key"] != "messages": setup.append((p["label"], p["tokens"]))
    chat = sorted(((name, n, tone) for (name, tone), n in sums.items() if n), key=lambda r: -r[1])
    setup.sort(key=lambda r: -r[1])
    if len(setup) > SETUP: setup = setup[:SETUP - 1] + [("Other", sum(n for _, n in setup[SETUP - 1:]))]
    setup = [(name, n, f"fixed-{i}" if i else "fixed") for i, (name, n) in enumerate(setup)]

    about = "" if rep["calibrated"] else "about "
    # Full is where it compacts, when it does.
    full = used / (compact_at or window) if compact_at or window else 0
    word, tone = (("Plenty of room", "good") if full < 0.5 else ("Filling up", "strong") if full < 0.85 else
                  ("Almost full", "warn") if full < 1 else ("Full", "warn"))
    if window:
        out = [pages.say(word, tone, f"{about}{amount(used)} of {amount(window)}, {pages.share(used, window)}"),
               pages.meter([(n / window, tone) for _, n, tone in chat + setup], compact_at / window)]
    else:
        out = [pages.say(f"{about}{amount(used)} used".capitalize(), "strong"), pages.say("Context size unknown", "quiet")]
    out.append(pages.say("Auto-compact is off" if not compact_at else "Compacts before the next reply" if used >= compact_at
                         else f"{amount(compact_at - used)} until it compacts", "quiet"))
    if cache: out.append(pages.say(cache, "quiet"))
    for label, note, rows in (("This chat", "shrinks when you compact", chat), ("Setup", "always there", setup)):
        if not rows: continue
        out += [pages.GAP, pages.head(label, amount(sum(n for _, n, _ in rows)), "strong", note)]
        out += [pages.part(name, amount(n), tone) for name, n, tone in rows]
    return out


def more(rep: dict) -> list:
    """What to add under the page: the files and commands that take the most of the chat, which
    are what to stop reading again, and how much of everything is loaded."""
    from handler.usage import amount
    out = []
    if big := rep["biggest"]:
        out.append(pages.head("Biggest in this chat", "", "strong"))
        out += [pages.row(b["label"], amount(b["tokens"]), f"{b['times']} times" if b["times"] > 1 else "",
                          b["tokens"] / (big[0]["tokens"] or 1)) for b in big]
    many = {"memory": "memories", "mcp": "MCP servers"}
    loaded = [pages.plural(s["count"], "MCP server" if s["key"] == "mcp" else s["noun"], many.get(s["key"], ""))
              for s in rep["sections"] if s["count"]]
    if loaded: out += [*([pages.GAP] if out else []), pages.head("Loaded", "", "strong"), pages.say("  " + ", ".join(loaded), "quiet")]
    return out


def _calibrate(parts: list, measured: int, estimate: int) -> bool:
    """Scale the estimated parts onto the measured prompt, if there is one. Only the estimated ones: the
    flat-rate categories are already closer to the truth than a character count could say about them, and
    stretching them to close a gap would corrupt the one number here that is not a guess.
    """
    flat = sum(part["tokens"] for part in parts if part.get("flat"))
    room, base = measured - flat, estimate - flat
    if measured <= 0 or base <= 0 or room <= 0: return False
    factor = room / base
    # A wild factor means the two are not measuring the same thing, a history rebuilt for
    # another provider or a just-cleared window, and scaling by it invents confidence.
    if not 0.4 <= factor <= 2.5: return False
    for part in parts:
        if not part.get("flat"): part["tokens"] = round(part["tokens"] * factor)
    return True
