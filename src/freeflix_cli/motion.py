"""Motion preferences.

`FREEFLIX_REDUCED_MOTION=1` (or the Settings toggle) disables decorative
animation — comet, logo shine, marching bars — while keeping the UI fully
usable and styled. This is the terminal twin of the OS "reduce motion"
setting, and it also cuts CPU on very slow machines / remote SSH sessions.
"""

import os
import time

_TRUE = {"1", "true", "yes", "on"}
_FALSE = {"0", "false", "no", "off"}


# A menu left open repainted itself 8 to 30 times a second for as long as it
# stayed there: a sixth of a processor, day and night, for the same picture.
# Its lights now rest when nobody has touched it for a while.
_REST_AFTER = 20.0
_touched_at = time.monotonic()


def touch() -> None:
    """Somebody is there: a key, a click or a new screen."""
    global _touched_at
    _touched_at = time.monotonic()


def resting() -> bool:
    """True when the decorative lights may stop until the next key."""
    return time.monotonic() - _touched_at > _REST_AFTER


def reduced() -> bool:
    """True when decorative animation should be skipped."""
    val = (os.environ.get("FREEFLIX_REDUCED_MOTION") or "").strip().lower()
    if val in _TRUE:
        return True
    if val in _FALSE:
        return False
    try:
        from .tracker import tracker
        return bool(tracker.data.get("reduced_motion", False))
    except Exception:
        return False
