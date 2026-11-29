"""Short, redacted reprs of a failing frame's variables (`frames[i].vars`, PROTOCOL.md).

The innermost frame of the program's own code gets its locals, the frame that called it only its
arguments: together they usually show the bad value and where it came in. Everything is capped
(about 300 bytes in all), names that look secret are hidden here as well as by glintd, and nothing
here may raise.
"""
from __future__ import annotations

import re
from types import FrameType
from typing import Any, Dict, Optional

TOTAL = 300  # bytes of names and reprs over both frames
ONE = 160  # characters per value
_SECRET = re.compile(r"pass|pwd|secret|token|api_?key|auth(?!ors?(?![a-z]))|cookie|session|credential|private|dsn|csrf|xsrf", re.I)


def short(v: Any, depth: int = 0) -> str:
    try:
        if v is None or isinstance(v, (bool, int, float)):
            r = repr(v)
        elif isinstance(v, (str, bytes)):
            r = repr(v[:ONE])
        elif isinstance(v, dict):
            items = []
            for k, x in list(v.items())[:8]:
                items.append(f"{k!r}: {'[redacted]' if isinstance(k, str) and _SECRET.search(k) else (short(x, depth + 1) if depth < 1 else '…')}")
            r = "{" + ", ".join(items) + (", …" if len(v) > 8 else "") + "}"
        elif isinstance(v, (list, tuple, set, frozenset)):
            seq = list(v)[:3]
            inner = ", ".join(short(x, depth + 1) if depth < 1 else "…" for x in seq)
            r = f"[{inner}{', …' if len(v) > 3 else ''}] ({len(v)})" if not isinstance(v, tuple) else f"({inner}{', …' if len(v) > 3 else ''})"
        else:
            fields = getattr(v, "__dict__", None)
            name = type(v).__name__
            if isinstance(fields, dict) and depth < 1:
                parts = [f"{k}={'[redacted]' if _SECRET.search(k) else short(x, depth + 1)}" for k, x in list(fields.items())[:6] if not k.startswith("_")]
                r = f"{name}({', '.join(parts)})"
            else:
                r = f"<{name}>"
    except Exception:
        r = "<?>"
    return r if len(r) <= ONE else r[: ONE - 1] + "…"


def frame_vars(frame: FrameType, args_only: bool, budget: int) -> Optional[Dict[str, str]]:
    """{name: repr} for `frame`, within `budget` bytes; None when there is nothing to show."""
    try:
        code = frame.f_code
        names = list(code.co_varnames[: code.co_argcount + code.co_kwonlyargcount])
        if not args_only:
            names += [n for n in frame.f_locals if n not in names]
        out: Dict[str, str] = {}
        used = 0
        for n in names:
            if n in ("self", "cls") or n.startswith("__") or n not in frame.f_locals:
                continue
            v = frame.f_locals[n]
            if callable(v) and not hasattr(v, "__dict__") or type(v).__name__ == "module":
                continue
            r = "[redacted]" if _SECRET.search(n) else short(v)
            if used + len(n) + len(r) + 2 > budget:
                break
            out[n] = r
            used += len(n) + len(r) + 2
        return out or None
    except Exception:
        return None
