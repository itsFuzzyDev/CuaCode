"""What is left on the person's own accounts: plan limits, credits and when they reset.

Asked of the provider with the key it already has, and only where the provider documents a
way to. Nothing is worked out here from token counts: a figure is what the provider said, or
there is none.
"""
import threading, time
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone

from handler import page as pages

# Ollama allows ten a minute and asks for one, so an answer is good for a minute.
KEEP = 60
TIMEOUT = 8

_kept, _lock = {}, threading.Lock()


def _in(when: str, now: datetime = None) -> str:
    """`resets in 3h 02m`, off the provider's own timestamp. "" for one that cannot be read."""
    try: at = datetime.fromisoformat(str(when).replace("Z", "+00:00"))
    except ValueError: return ""
    if at.tzinfo is None: at = at.replace(tzinfo=timezone.utc)
    mins = int((at - (now or datetime.now(timezone.utc))).total_seconds() // 60)
    if mins < 1: return "resets now"
    days, hours, mins = mins // 1440, mins % 1440 // 60, mins % 60
    if days: return f"resets in {days}d {hours}h"
    return f"resets in {hours}h {mins:02d}m" if hours else f"resets in {mins}m"


def _money(n, sign: str = "$") -> str: return f"{sign}{float(n):,.2f}"


def _limit(label: str, used: float, note: str = "", value: str = "") -> dict:
    """One limit, as how much of it is gone. Amber once it is close enough to plan around."""
    return {**pages.row(label, value or f"{round(used * 100)}% used", note, used, "warn" if used >= 0.8 else "chat"),
            "track": True}


def _ollama(d: dict) -> list:
    inc, out = d.get("included") or {}, []
    for key, label in (("session", "Session"), ("weekly", "Weekly")):
        if isinstance(w := inc.get(key), dict) and w.get("remaining_percent") is not None:
            out.append(_limit(label, 1 - w["remaining_percent"] / 100, _in(w.get("resets_at"))))
    if inc.get("allowance_usd"):
        left, whole = inc.get("balance_usd") or 0, inc["allowance_usd"]
        out.append(_limit("Included credits", 1 - left / whole, _in((inc.get("period") or {}).get("until")),
                          f"{_money(left)} of {_money(whole)} left"))
    if extra := (d.get("purchased") or {}).get("balance_usd"):
        out.append(pages.row("Credits you bought", f"{_money(extra)} left"))
    return out


def _openrouter(d: dict) -> list:
    d, out = d.get("data") or {}, []
    if d.get("limit"):
        left, every = d.get("limit_remaining") or 0, d.get("limit_reset")
        out.append(_limit("Limit on this key", 1 - left / d["limit"], f"resets {every}" if every else "",
                          f"{_money(left)} of {_money(d['limit'])} left"))
    for key, label in (("usage_daily", "Spent today"), ("usage_weekly", "Spent this week"), ("usage_monthly", "Spent this month")):
        if d.get(key) is not None: out.append(pages.row(label, _money(d[key])))
    return out


def _deepseek(d: dict) -> list:
    return [pages.row("Balance", f"{_money(b['total_balance'], '¥' if b.get('currency') == 'CNY' else '$')} left")
            for b in d.get("balance_infos") or [] if b.get("total_balance") is not None]


def _synthetic(d: dict) -> list:
    s = d.get("subscription") or {}
    if not s.get("limit"): return []
    done = s.get("requests") or 0
    return [_limit("Requests", done / s["limit"], _in(s.get("renewsAt")), f"{done:,.0f} of {s['limit']:,.0f} used")]


# Provider entry: its name as it writes it, where to ask, and how to read the answer.
#   https://docs.ollama.com/api/balance
#   https://openrouter.ai/docs/api/api-reference/api-keys/get-current-key
#   https://api-docs.deepseek.com/api/get-user-balance
#   https://dev.synthetic.new/docs/synthetic/quotas
READERS = {
    "ollama": ("Ollama", "https://ollama.com/api/balance", _ollama),
    "openrouter": ("OpenRouter", "https://openrouter.ai/api/v1/key", _openrouter),
    "deepseek": ("DeepSeek", "https://api.deepseek.com/user/balance", _deepseek),
    "Synthetic": ("Synthetic", "https://api.synthetic.new/v2/quotas", _synthetic),
}


def _get(url: str, key: str) -> dict:
    import httpx
    r = httpx.get(url, timeout=TIMEOUT, headers={"Authorization": f"Bearer {key}"})
    if r.status_code in (401, 403): raise ValueError("it did not accept the key")
    if r.status_code >= 400: raise ValueError(f"it answered {r.status_code} {r.reason_phrase}".strip())
    d = r.json()
    if not isinstance(d, dict): raise ValueError("its answer could not be read")
    return d


def _key(name: str) -> str:
    from handler import config
    key = (config.api_key(name) or "").strip()
    return key[7:].strip() if key.lower().startswith("bearer ") else key


def _one(name: str, key: str) -> list:
    """One account's rows, or a sentence on why there are none."""
    title, url, read = READERS[name]
    with _lock:
        at, k, rows = _kept.get(name, (0, "", None))
    if rows is not None and k == key and time.monotonic() - at < KEEP: return rows
    try: rows = read(_get(url, key)) or [pages.say("No limits", "quiet")]
    except Exception as e:
        why = str(e) if isinstance(e, ValueError) and str(e).startswith("it") else "it could not be reached"
        return [pages.head(title, "", "strong"), pages.say(why[0].upper() + why[1:], "warn")]
    # The limit that is closest decides, since it is the one that stops the work.
    gone = max((r["bar"] for r in rows if r.get("track")), default=None)
    note = "" if gone is None else "all used" if gone >= 1 else "running low" if gone >= 0.8 else "plenty left" if gone < 0.5 else ""
    rows = [pages.head(title, "", "warn" if gone is not None and gone >= 0.8 else "strong", note), *rows]
    with _lock: _kept[name] = (time.monotonic(), key, rows)
    return rows


def standing(active: str) -> list:
    """What to show while the accounts are asked: what they last said, or that they are being
    asked. None when there is nobody to ask, or every answer is still good."""
    names = _names(active)
    with _lock: kept = {n: _kept.get(n) for n in names}
    if all(k and k[1] == _key(n) and time.monotonic() - k[0] < KEEP for n, k in kept.items()): return None
    out = []
    for k in kept.values(): out += [*k[2], pages.GAP] if k else []
    return out or [pages.say("Checking limits...", "quiet"), pages.GAP]


def _names(active: str) -> list:
    """The accounts there is a key for, the one in use first."""
    return sorted((n for n in READERS if _key(n)), key=lambda n: n != active)


def page(active: str) -> list:
    """Every account there is a key for, as rows."""
    names = _names(active)
    out = []
    if names:
        with ThreadPoolExecutor(len(names)) as pool:
            for rows in pool.map(lambda n: _one(n, _key(n)), names): out += [*rows, pages.GAP]
    return out
