"""Call sites, stack frames and the origin block of each envelope."""

from __future__ import annotations

import os
import platform
import socket
import sys
import sysconfig
from types import FrameType, TracebackType
from typing import Any, Dict, List, Optional

from . import _config

SDK = "glint-python/0.2.10"

_PKG_DIR = os.path.dirname(os.path.abspath(__file__)) + os.sep
# The standard library's folders, as sysconfig names them and as they were loaded (in a venv,
# sysconfig can name the real folder while modules load through a symlink, or the other way round).
_STDLIB = tuple(
    {
        q
        for p in (sysconfig.get_paths().get("stdlib"), sysconfig.get_paths().get("platstdlib"), os.path.dirname(os.__file__))
        if p
        for q in (os.path.abspath(p) + os.sep, os.path.realpath(p) + os.sep)
    }
)
_RUNTIME = f"{platform.python_implementation().lower()} {platform.python_version()}"
try:
    _HOST: Optional[str] = socket.gethostname()
except Exception:
    _HOST = None


def _in_package(filename: str) -> bool:
    return os.path.abspath(filename).startswith(_PKG_DIR)


def _is_vendor(path: str) -> bool:
    return "site-packages" in path or "dist-packages" in path or path.startswith(_STDLIB)


def _frame(filename: str, line: int, fn: str) -> Dict[str, Any]:
    path = os.path.abspath(filename)
    return {"file": path, "line": int(line), "fn": fn, "vendor": _is_vendor(path)}


def call_site() -> Dict[str, Any]:
    """The first frame outside this package: the user's call site."""
    frame: Optional[FrameType] = sys._getframe(1)
    while frame is not None and _in_package(frame.f_code.co_filename):
        frame = frame.f_back
    if frame is None:
        return {}
    code = frame.f_code
    return {"file": os.path.abspath(code.co_filename), "line": frame.f_lineno, "fn": code.co_name}


def frames_from_traceback(tb: Optional[TracebackType]) -> List[Dict[str, Any]]:
    """Innermost frame first (the traceback object lists outermost first). The innermost frame of
    the program's own code carries its locals as `vars`, the one that called it its arguments."""
    frames: List[Dict[str, Any]] = []
    live: List[FrameType] = []
    while tb is not None:
        code = tb.tb_frame.f_code
        frames.append(_frame(code.co_filename, tb.tb_lineno, code.co_name))
        live.append(tb.tb_frame)
        tb = tb.tb_next
    frames.reverse()
    live.reverse()
    try:
        from ._values import TOTAL, frame_vars

        app = [i for i, f in enumerate(frames) if not f["vendor"] and not _in_package(f["file"])]
        budget = TOTAL
        for k, i in enumerate(app[:2]):
            v = frame_vars(live[i], args_only=k == 1, budget=budget)
            if v:
                frames[i]["vars"] = v
                budget -= sum(len(a) + len(b) + 2 for a, b in v.items())
    except Exception:
        pass
    return frames


def frames_from_stack(frame: Optional[FrameType]) -> List[Dict[str, Any]]:
    """Innermost first, starting at `frame` and walking outwards; skips this package's frames."""
    frames: List[Dict[str, Any]] = []
    while frame is not None:
        if not _in_package(frame.f_code.co_filename):
            frames.append(_frame(frame.f_code.co_filename, frame.f_lineno, frame.f_code.co_name))
        frame = frame.f_back
    return frames


def origin(site: Dict[str, Any]) -> Dict[str, Any]:
    o: Dict[str, Any] = {"lang": "python", "sdk": SDK, "runtime": _RUNTIME, "pid": os.getpid()}
    if _HOST:
        o["host"] = _HOST
    try:
        o["cwd"] = os.getcwd()
    except OSError:
        pass
    if _config.settings.path_map:
        o["path_map"] = _config.settings.path_map
    o.update(site)
    return o
