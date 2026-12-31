"""A page of figures, as rows a frontend draws without knowing what they are about.

`/context` and `/usage` both answer with one, under `page`, and what a person can ask to see
under it, as `more`. The words and the numbers are decided here; how wide a column is and what colour a tone has is the frontend's.

    {"say": "...", "tone": "strong", "right": "72k left"}
                                                        a sentence, and what is at the far end
    {"meter": [[0.3, "chat"], [0.1, "fixed"]], "mark": 0.4}
                                                        shares of one whole, and a point on it
    {"head": "This chat", "value": "38k", "note": "...", "tone": ""}
                                                        what the rows under it add up to, and mean
    {"row": "Thinking", "value": "12k", "note": "31%", "bar": 0.6, "tone": "chat"}
    ... "track": true                                    the bar is out of a whole, so the rest shows,
                                                        and it comes before the value
    ... "swatch": true                                   the row is a part of the meter, in its colour
    {"stats": [["Today", "142k"]], "spark": [0.3, 1]}    totals side by side, and a small chart
    {}                                                  a gap

Tones: strong, text, quiet, good, warn, chat, fixed, and for the kinds of work read, run, think,
edit and look. `fixed-1`, `fixed-2` and so on are darker shades of fixed. A frontend draws a tone it does not know as text, and a row it does not know as a gap.
"""
GAP = {}


def say(text: str, tone: str = "text", right: str = "") -> dict:
    return {"say": text, "tone": tone, **({"right": right} if right else {})}


def meter(parts: list, mark: float = None) -> dict:
    return {"meter": [[round(min(max(share, 0), 1), 4), tone] for share, tone in parts],
            **({"mark": round(mark, 4)} if mark and 0 < mark < 1 else {})}


def head(label: str, value: str = "", tone: str = "", note: str = "") -> dict:
    return {"head": label, "value": value, "tone": tone, **({"note": note} if note else {})}


def row(label: str, value: str, note: str = "", bar: float = None, tone: str = "chat") -> dict:
    return {"row": label, "value": value, "note": note, "tone": tone,
            **({} if bar is None else {"bar": round(min(max(bar, 0), 1), 4)})}


def part(label: str, value: str, tone: str) -> dict:
    """A row for one part of the meter."""
    return {**row(label, value, tone=tone), "swatch": True}


def stats(totals: list, spark: list = ()) -> dict:
    return {"stats": [list(t) for t in totals], **({"spark": [round(n, 4) for n in spark]} if spark else {})}


def share(part: float, whole: float) -> str:
    """`31%`, and `<1%` for what is there and rounds to nothing."""
    if not whole or not part: return "0%"
    return "<1%" if part * 100 / whole < 1 else f"{round(part * 100 / whole)}%"


def plural(n: int, what: str, more: str = "") -> str:
    return f"{n:,} {what if n == 1 else more or what + 's'}"
