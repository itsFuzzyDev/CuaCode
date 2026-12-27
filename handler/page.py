"""A page of figures, as rows a frontend draws without knowing what they are about.

`/context` and `/usage` both answer with one, under `page`. The words and the numbers are
decided here; how wide a column is and what colour a tone has is the frontend's.

    {"say": "...", "tone": "strong"}                    a sentence
    {"meter": [[0.3, "chat"], [0.1, "fixed"]], "mark": 0.4}
                                                        shares of one whole, and a point on it
    {"head": "This chat", "value": "38k", "tone": ""}   what the rows under it add up to
    {"row": "Thinking", "value": "12k", "note": "31%", "bar": 0.6, "tone": "chat"}
    ... "track": true                                    the bar is out of a whole, so the rest shows
    {}                                                  a gap

Tones: strong, text, quiet, good, warn, chat, fixed.
"""
GAP = {}


def say(text: str, tone: str = "text") -> dict: return {"say": text, "tone": tone}


def meter(parts: list, mark: float = None) -> dict:
    return {"meter": [[round(min(max(share, 0), 1), 4), tone] for share, tone in parts],
            **({"mark": round(mark, 4)} if mark and 0 < mark < 1 else {})}


def head(label: str, value: str = "", tone: str = "") -> dict:
    return {"head": label, "value": value, "tone": tone}


def row(label: str, value: str, note: str = "", bar: float = None, tone: str = "chat") -> dict:
    return {"row": label, "value": value, "note": note, "tone": tone,
            **({} if bar is None else {"bar": round(min(max(bar, 0), 1), 4)})}


def share(part: float, whole: float) -> str:
    """`31%`, and `<1%` for what is there and rounds to nothing."""
    if not whole or not part: return "0%"
    return "<1%" if part * 100 / whole < 1 else f"{round(part * 100 / whole)}%"


def plural(n: int, what: str, more: str = "") -> str:
    return f"{n:,} {what if n == 1 else more or what + 's'}"
