"""The models a provider offers and what each can do, for a list a person chooses from.

Kept in `~/.cuacode/models.json`, so that the list opens at once. The provider is asked again
every time, and about a model it has already described once a week.
"""
import difflib, threading, time

from handler import config
from handler.agent import effort, providers
from handler.session import store

WEEK = 7 * 24 * 3600
# How many of the models the latest chats were on are listed as recent.
RECENT = 3
_lock = threading.Lock()


def _path(): return store.home() / "models.json"


def _kept(name: str) -> dict:
    row = (store.read_json(_path()) or {}).get(name)
    row = row if isinstance(row, dict) else {}
    return {"models": row.get("models") or [], "facts": row.get("facts") or {}}


def _keep(name: str, row: dict):
    with _lock: store.write_json(_path(), {**(store.read_json(_path()) or {}), name: row})


def _used(name: str) -> list:
    """The models of this provider that the latest chats were on."""
    return list(dict.fromkeys(s["model"] for s in store.list_sessions(include_scheduled=False)
                              if s.get("provider") == name and s.get("model") and not s.get("parent")))


def near(name: str, model: str) -> list | None:
    """Up to three models with a name like this one, when the provider says that it does not have
    it. None when it has, and when nobody can say."""
    if config.entry(name).get("base_url") or model in _kept(name)["models"]: return None
    # The list on disk can be older than the model, so the provider is asked before it is refused.
    p = providers.new(name)
    p.setup(config.api_key(name))
    found = p.models()
    # A provider that does not answer can still give the shortlist that ships with CuaCode.
    if not found or model in found or set(found) <= set(getattr(p, "model_scores", None) or {}): return None
    return difflib.get_close_matches(model, found, 3, 0.5)


def _payload(name: str, row: dict, used: list, listed: bool, error: str = "") -> dict:
    cfg, file = config.current(), config.load()
    active, known = config.model_for(name, cfg), config.entry(name, cfg)
    info = {}
    for m in row["models"]:
        said = row["facts"].get(m) or {}
        caps = said.get("caps") or config.model_caps(name, m, cfg)
        # One that cannot hold a conversation is no choice here.
        if caps and "completion" not in caps and m != active: continue
        sees = "vision" in caps if caps else False if m in (known.get("blind_models") or []) else None
        info[m] = {"window": config.local_param(name, m, "context_window", cfg) or said.get("window") or 0, "sees": sees,
                   "thinks": "thinking" in caps if caps else None, "tools": "tools" in caps if caps else None}
    default = config.model_for(name, file) if file.get("active") == name else ""
    scores = getattr(providers.get(name), "model_scores", {}) or {}
    recent = [m for m in dict.fromkeys([active, default, *used[:RECENT]]) if m in info]
    best = sorted((m for m in scores if m in info and m not in recent), key=lambda m: -scores[m])
    return {"provider": name, "models": list(info), "listed": listed, "active": active, "default": default,
            "blind": sorted(m for m, i in info.items() if i["sees"] is False),
            "info": info, "recent": recent, "recommended": best, "efforts": list(effort.LADDER), **({"error": error} if error else {})}


def listing(name: str, send) -> dict:
    """The list, as the last of up to three answers. `send` is handed the ones before it: what is
    on disk, and then the provider's own list while the new models in it are looked up."""
    row, used = _kept(name), _used(name)
    if row["models"]: send(_payload(name, row, used, True))
    key = config.api_key(name)
    p = providers.new(name)
    p.setup(key)
    found = p.models()
    if found is None:
        why = "" if row["models"] else (f"{name} did not send its list of models" if key else f"There is no API key for {name}")
        return _payload(name, row, used, bool(row["models"]), why)
    now = time.time()
    fresh = {m: f for m, f in row["facts"].items() if m in found and now - (f.get("at") or 0) < WEEK}
    asked = [m for m in found if m not in fresh]
    row = {"models": found, "facts": {**{m: f for m, f in row["facts"].items() if m in found}, **fresh}}
    if asked and hasattr(p, "facts"):
        send(_payload(name, row, used, True))
        # Silence is kept as well, or a provider that says nothing is asked every time.
        if (got := p.facts(asked)) is not None:
            row["facts"].update({m: {**got.get(m, {}), "at": now} for m in asked})
    _keep(name, row)
    return _payload(name, row, used, True)
