"""Eyes for a model that has none.

The agent loop withholds image-returning tools from a provider that cannot accept
images, which leaves a blind model no way to answer "what does that error say". So
the image goes to a sighted provider from the same config, run as a subagent with the
picture in its first message; only the looking is delegated.

Images are fetched by dispatching the existing tools against the full registry rather
than the filtered one the model sees: screenshot is hidden from this model and still
has to run for it. On a Mac it is look, which this model has and gets no picture from.
"""
import platform

from handler.agent.providers.base import images_of
from handler.agent.ephemeral import AgentSpec, run as run_agent

SYSTEM = """You are looking at an image on behalf of a model that cannot see it.
It asked one question. Answer that question.

- Copy text exactly, character for character: error messages, values, labels,
  filenames, code. The other model cannot check what you write.
- Say only what is in the image. Do not fill in what an interface like this
  usually shows.
- If the image does not answer the question, say so, and say what it does show.
- Do not give coordinates unless asked. They are not accurate enough to click."""

SCHEMA = {"properties": {
    "description": {"type": "string",
                    "description": "The answer to the question, as briefly as it can be answered."},
    "text": {"type": "string",
             "description": "Text visible in the image, verbatim, where it bears on the question. Empty if none does."},
    "answers": {"type": "boolean",
                "description": "False if the image does not actually answer what was asked."}},
    "required": ["description", "answers"]}

# What fills {using_apps} in Description.md. On a Mac an app can be used without seeing it.
_USING_APPS = """You cannot operate an interface with this, because clicking needs exact coordinates. If the user wants
you to use an app, tell them it needs a model that can see. Do not tell them that you cannot read the
screen."""
_USING_APPS_MAC = """Pass source "app:Safari" to ask about one app's window, which can be behind others.

You do not need this to work in an app. look and act give you a numbered list of what is in a window,
and steps take those numbers. Use this for what the list does not say, such as a chart, a colour or an
icon without a name."""


def describe(body: str) -> str:
    return body.replace("{using_apps}", _USING_APPS_MAC if platform.system() == "Darwin" else _USING_APPS)


def run(args: dict, ctx) -> dict:
    from tools.loader import registry
    from tools.loader import dispatch
    from handler import config

    candidates = config.lookers()
    if not candidates:
        return {"error": "no vision-capable provider is configured with a key, "
                         "so there is nothing that can look at this. The user names one "
                         "under \"vision\" in config.json"}

    source = (args.get("source") or "screen").strip()
    reg = registry()
    app = source[4:].strip() if source.lower().startswith("app:") else ""
    if "look" in reg and (app or source.lower() == "screen"):
        from tools import _mac
        # The caller cannot see, and the one this goes to can. `keep`, because the caller has
        # numbers from its own last look and never gets the ones from this.
        seeing = type(ctx)(ctx) if ctx is not None else {}
        seeing["vision"] = True
        try: got = {"result": _mac.result(seeing, _mac.ask(seeing, "look", app=app, keep=True) if app else _mac.ask(seeing, "screen"))}
        except RuntimeError as e: got = {"error": str(e)}
    elif source.lower() == "screen":
        got = dispatch(reg, "screenshot", {}, ctx=ctx)
    else:
        got = dispatch(reg, "photos", {"sources": [source], "max_size": 1400}, ctx=ctx)
    if got.get("error"): return {"error": f"could not load the image: {got['error']}"}
    images = images_of((got or {}).get("result") or {})
    if not images: return {"error": f"no image came back for {source!r}"}

    # Down the list rather than at the first name: the vision flag is per provider while
    # vision is a property of the model, so a provider that looks sighted on paper can
    # still be pointed at a text-only model, which is only discoverable by asking it. A
    # refusal is written down so no later call picks it again.
    tried = []
    for provider, model in candidates:
        used = model or config.model_for(provider)
        r = run_agent(AgentSpec(name="eyes", tools=[], effort="low", max_rounds=3,
                                system=SYSTEM, schema=SCHEMA, provider=provider,
                                model=model or None),
                      f"Question: {args['question']}", ctx=ctx, images=images)
        if not r.get("error"):
            out = dict(r["output"])
            # Named, because this is another model's account and the caller should weigh
            # it as one, and because a picture of the screen went to it.
            out["provider"] = f"{provider}/{used}"
            return out
        tried.append(f"{provider}/{used}: {r['error']}")
        # Every candidate gets a turn regardless of how the last one failed: a local
        # server that is not running says nothing about a hosted one. Only an outright
        # refusal to accept images is worth writing down.
        if config.is_image_rejection(r["error"]):
            config.learn_blind(provider, used)

    return {"error": "nothing could look at this image. " + "; ".join(tried)}
