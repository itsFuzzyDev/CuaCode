"""Did the pointer event actually happen.

A posted pointer event can be dropped and the call still returns as though it had worked. The only way to tell from inside is to read the pointer back, because the event carries the cursor with it.
The read cannot be immediate: the post is asynchronous and the cursor moves a few milliseconds later, so it polls until the pointer arrives rather than reading once, which would report a phantom dropped click in front of a user.
"""

import time

_DEADLINE = 0.25      # seconds to wait for the pointer to arrive; ~24x the worst case seen
_GAP = 0.001          # between reads; a read costs ~30us, so this is nearly all sleep
_TOLERANCE = 1        # px, for the rounding between logical points and the read-back

_UNKNOWN = ("the pointer is not where the event was aimed. It may have been off-screen and "
            "clamped, moved afterwards by the user or the app, or stopped before it reached "
            "the target. Check the next screenshot before re-aiming")


def verify(plat, x: int, y: int) -> dict:
    """Result fields describing where the pointer actually ended up.

    Empty when it arrived where it was sent, and on a platform whose module defines no cursor() to ask:
    an absent read-back reports nothing rather than guessing."""
    read = getattr(plat, "cursor", None)
    if read is None:
        return {}
    deadline = time.monotonic() + _DEADLINE
    while True:
        landed = read()
        if landed is None:
            return {}
        if abs(landed[0] - x) <= _TOLERANCE and abs(landed[1] - y) <= _TOLERANCE:
            return {}
        if time.monotonic() >= deadline:
            return {"landed_at": list(landed), "warning": _UNKNOWN}
        time.sleep(_GAP)
