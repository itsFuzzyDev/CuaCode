from tools._parser.FromProvider import ToolCall
from handler.agent import providers
from handler import peers
from handler.session import store

# What a model is told about the block its own past was turned into. Each line is there for
# something models did without it: started over, reported on the compaction, or edited a
# file from memory.
COMPACTED = """<compacted>
This conversation became too long for the context, so its earlier part was compacted into the text
below. You are the same agent in the same conversation, in the middle of the work. Continue from the
messages after this block. Do not start over, do not redo what is listed as done, and do not mention
the compaction unless you are asked about it.

- What the person said is below, word for word, and all of it still holds. A later message wins over
  an earlier one. If the note disagrees with their words or with the files, the note is wrong.
- File contents and command output from before this point are gone. Read a file again before you
  change it.
- If you need a detail that is not here, look it up and do not guess. `history(id)` gives a section's
  summary, and `history(id, mode="full")` gives its original messages.

"""


def to_messages(records: list[dict], provider: str, vision: bool = None) -> list[dict]:
    """Records -> provider messages, by running the same adapters the live loop
    runs, so a reload cannot drift from what the agent actually sent.

    Tool results are flushed a round at a time rather than one per record, matching
    the loop: anthropic and gemini require every result from a round in a single
    message.

    The calls are rebuilt from the canonical record every time. A record holds names
    and args, not the shape some dialect wrapped them in: that shape belongs to the
    wire, the wire changes under a provider, and a session has to open after it does.
    """
    # Its own instance, never the shared singleton: result_messages re-inflates
    # stored images off p.vision, so vision has to be set from config here or the
    # class default fails the next request on a model that cannot see.
    from handler import config          # imported late: config imports providers
    p = providers.new(provider)
    p.vision = config.can_see(provider) if vision is None else vision
    msgs, calls, i, pending = [], [], 0, []
    compacted = None        # the turn a compact record became, while it is the last one

    def flush():
        nonlocal pending
        if pending:
            msgs.extend(p.result_messages(pending))
            pending = []

    for rec in records:
        t = rec.get("t")
        if t == "user":
            flush()
            attached, text = rec.get("images") or [], store.said_by(store.spoken(rec.get("text", ""), rec.get("voice")), rec.get("sender"))
            if msgs and msgs[-1] is compacted and isinstance(compacted["content"], str):
                # The kept end can start on the person's own message, which then shares
                # the turn the compacted block is in.
                text = msgs.pop()["content"] + "\n\n" + text
            turn = p.user_message(text, [i.get("b64", "") for i in attached])
            # Same helper and source as the live path, so a reopened turn is the one
            # that was sent.
            providers.append_user_text(turn, providers.attachment_note(attached))
            providers.append_user_text(turn, rec.get("clock") or "")
            msgs.append(turn)
        elif t in ("recall", "peer"):
            # A runtime note or a peer's words ride the user turn they were attached
            # to (anthropic rejects two user messages in a row, and both are notes
            # about that turn); standalone if there is no user turn behind them.
            # A peer keeps its tag here, so reopening a conversation still says
            # these words were another agent's and not the person's.
            flush()
            text = (peers.render({"from": rec.get("from", ""), "from_name": rec.get("from_name", ""),
                                 "from_cwd": rec.get("from_cwd", ""), "ts": rec.get("ts", ""),
                                 "body": rec.get("text", "")})
                    if t == "peer" else rec.get("text", ""))
            if msgs and msgs[-1].get("role") == "user":
                # append_user_text rather than concatenation: a user turn with an
                # attachment holds its words in a content block, not a string, and the
                # note belongs in that block.
                providers.append_user_text(msgs[-1], text)
            else:
                msgs.append({"role": "user", "content": text})
        elif t == "compact":
            # What the earlier conversation was replaced with. It opens the history as a
            # user turn, since one that starts with an assistant message is rejected, and
            # its frame says what it is: nothing downstream may take it for something the
            # person typed, or take the past for the present.
            flush()
            text = COMPACTED + (rec.get("text") or "") + "\n</compacted>"
            # In the same turn, because a second user message right behind this one is a
            # 400 on anthropic, and marked as under way, or it reads as just asked.
            if rec.get("request"):
                text += ("\n\nThis is the request you were in the middle of when that happened. The "
                         "messages after it are your work on it so far.\n\n" + rec["request"])
            if msgs and msgs[-1].get("role") == "user":
                providers.append_user_text(msgs[-1], text)
            else:
                msgs.append({"role": "user", "content": text})
            compacted = msgs[-1]
        elif t == "assistant":
            flush()
            # Rebuilt from the canonical calls, which are names and args and nothing dialect
            # shaped. Ids are positional in every parser we have, so replaying the calls in
            # order regenerates the exact ids the tools ran under.
            native = p.native_calls(rec.get("calls", []))
            msgs.append(p.assistant_message(rec.get("thinking", ""), rec.get("content", ""), native))
            calls, i = p.parse_calls(native), 0
        elif t == "tool":
            # Call ids are positional in every parser we have, so replaying the calls
            # in order regenerates the exact ids the tools ran under.
            call = calls[i] if i < len(calls) else ToolCall(f"call_{i}", rec.get("name", ""), {})
            i += 1
            pending.append((call, rec.get("result", {})))
    flush()
    return msgs
