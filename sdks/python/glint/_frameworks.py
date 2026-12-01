"""Framework integrations, with no code: the global shim (glint_builtin.py) calls patch() when a
framework module is imported, and this module hooks in.

- Django: each request (sync and async) is a run with one root event; SQL of every connection
  through execute_wrappers; exceptions through got_request_exception; logging records.
- Flask: each request through Flask.wsgi_app; unhandled exceptions; logging records.
- FastAPI and Starlette: each HTTP request through Starlette.__call__; unhandled exceptions.
- SQLAlchemy: every statement of every Engine (Flask-SQLAlchemy, SQLModel, plain SQLAlchemy).
- requests and httpx: failed outgoing calls (connection errors, 4xx and 5xx).
- Celery and RQ: each task or job a worker runs is a run of its own, through Celery's task
  signals and RQ's Job.perform; its exception, SQL and logs belong to that run.

The root event of a request is a core.measure named like "GET /orders/<id> → 500 · shop.views.order"
with the method, route, view, status, time, memory and number of queries, and `components`: per
component (the app's own modules, third-party packages, the framework), its queries, their time
and its problems. Under it, the request's phases ("middleware", "view shop.views.order", "render
shop/order.html", "response middleware"), and under each phase what was sent while it ran. Every
query, exception and log names its component (docs/design/request-trace.md).
GLINT_FRAMEWORKS=off turns all of it off.
"""

from __future__ import annotations

import contextvars
import logging
import os
import re
import sys
import time
from typing import Any, Callable, Dict, List, Optional, Tuple

from . import _config, _encode, _ids, _origin, _transport

_SHIM = os.path.join("python-shim", "glint_builtin.py")


def _glint():
    import glint  # the package this module belongs to

    return glint


class _Req:
    __slots__ = ("framework", "method", "path", "url", "root", "run", "t0", "queries", "sql_ms", "route", "view", "func", "tokens", "headers", "body", "body_bytes", "body_note", "replay_of", "marks", "phase", "by", "error")

    def __init__(self, framework: str, method: str, path: str, url: str) -> None:
        self.framework = framework
        # What replay needs (POST /v1/replay): headers and the first BODY_MAX bytes of the body.
        # glintd redacts secrets in both before they are stored.
        self.headers: Dict[str, str] = {}
        self.body = bytearray()
        self.body_bytes = 0
        self.body_note: Optional[str] = None
        self.replay_of: Optional[str] = None
        self.method = method
        self.path = path
        self.url = url
        self.root = _ids.ulid()
        self.run = "python-" + self.root
        self.t0 = time.perf_counter()
        self.queries = 0
        self.sql_ms = 0.0
        self.route: Optional[str] = None
        self.view: Optional[str] = None
        self.func: Any = None
        self.tokens: Tuple[Any, ...] = ()
        # Phases (label, start, id, function), the one running now, and per component
        # [queries, query ms, problems]: docs/design/request-trace.md.
        self.marks: List[Tuple[str, float, str, Any]] = []
        self.phase: Optional[str] = None
        self.by: Dict[Optional[str], List[float]] = {}
        self.error: Optional[BaseException] = None  # what escaped the view, reported under its phase


_REQ: "contextvars.ContextVar[Optional[_Req]]" = contextvars.ContextVar("glint_request", default=None)


class _Job:
    """A Celery task or an RQ job being run (begin_job, end_job)."""

    __slots__ = ("framework", "kind", "name", "job_id", "info", "func", "root", "run", "t0", "queries", "sql_ms", "failed", "nested", "tokens", "marks", "phase", "by")

    def __init__(self, framework: str, kind: str, name: str, job_id: Any, info: Dict[str, Any], func: Any) -> None:
        self.framework = framework
        self.kind = kind  # "task" or "job": the first word of the root's name
        self.name = name
        self.job_id = None if job_id is None else str(job_id)
        self.info = info
        self.func = func
        self.root = _ids.ulid()
        self.run = "python-job-" + self.root
        self.t0 = time.perf_counter()
        self.queries = 0
        self.sql_ms = 0.0
        self.failed = False
        self.nested = False
        self.tokens: Tuple[Any, ...] = ()
        self.marks: List[Tuple[str, float, str, Any]] = []
        self.phase: Optional[str] = None
        self.by: Dict[Optional[str], List[float]] = {}


_JOB: "contextvars.ContextVar[Optional[_Job]]" = contextvars.ContextVar("glint_job", default=None)

# An exception is reported once: report() marks the exception object itself. Exceptions cannot be
# weakly referenced, and a bare id() is reused as soon as one is freed, which used to drop a later,
# different error. The few objects that refuse an attribute are kept alive in a short list instead,
# so their ids cannot be reused while they are in it.
_MARK = "_glint_reported"
_unmarkable: List[BaseException] = []


def _on() -> bool:
    v = os.environ.get("GLINT_FRAMEWORKS", "").strip().lower()
    return _config.settings.enabled and v not in ("0", "off", "false", "no")


def _emit(kind: str, payload: Any, meta: Optional[Dict[str, Any]] = None, site: Optional[Dict[str, Any]] = None, event_id: Optional[str] = None, parent: Optional[str] = None) -> Optional[str]:
    return _glint()._emit(kind, payload, meta, site if site is not None else app_site(), event_id, parent)


def _is_ours(filename: str) -> bool:
    return _origin._in_package(filename) or filename.endswith(_SHIM) or filename.endswith("glint_builtin.py")


def app_site() -> Dict[str, Any]:
    """The first frame of the app's own code: outside site-packages, the stdlib and Glint."""
    frame = sys._getframe(1)
    while frame is not None:
        name = frame.f_code.co_filename
        if not _is_ours(name) and not _origin._is_vendor(os.path.abspath(name)) and not name.startswith("<"):
            return {"file": os.path.abspath(name), "line": frame.f_lineno, "fn": frame.f_code.co_name}
        frame = frame.f_back
    return {}


def _func_site(func: Any) -> Dict[str, Any]:
    try:
        while hasattr(func, "__wrapped__"):
            func = func.__wrapped__
        func = getattr(func, "view_class", func)
        code = getattr(func, "__code__", None)
        if code is None and hasattr(func, "__call__"):
            code = getattr(func.__call__, "__code__", None)
        if code is not None:
            return {"file": os.path.abspath(code.co_filename), "line": code.co_firstlineno, "fn": getattr(func, "__qualname__", code.co_name)}
    except Exception:
        pass
    return {}


def _func_name(func: Any) -> Optional[str]:
    try:
        while hasattr(func, "__wrapped__"):
            func = func.__wrapped__
        return f"{func.__module__}.{func.__qualname__}"
    except Exception:
        return None


# ---------------------------------------------------------------- request trace: phases, components
#
# docs/design/request-trace.md. A request is a call tree of its phases ("middleware", "view
# shop.views.order", "render shop/order.html", "response middleware"): phase() starts the next one,
# and everything sent from then on names it as its parent instead of the root (glint._phase_of).
# The phase measures go out when the request ends. Every query, exception and log says whose code
# it came from (component_of), and the root sums them up per component.

MAX_PHASES = 24


def phase(owner: Any, label: str, func: Any = None) -> None:
    """Ends the running phase of a request or job and starts `label`. Costs microseconds: no stack
    walk. The same label twice in a row is one phase. The phase that ended is sent now, so it comes
    before what the next one sends (the window orders a measure by what was sent inside it, or by
    itself when nothing was). Never raises."""
    if owner is None:
        return
    try:
        marks = owner.marks
        if (marks and marks[-1][0] == label) or len(marks) >= MAX_PHASES:
            return
        now = time.perf_counter()
        if marks:
            _send_phase(owner, marks[-1], now)
        pid = _ids.ulid()
        marks.append((label, now, pid, func))
        owner.phase = pid
    except Exception:
        pass


def in_phase(owner: Any, prefix: str) -> bool:
    try:
        return bool(owner is not None and owner.marks and owner.marks[-1][0].startswith(prefix))
    except Exception:
        return False


def _phase_of(parent: str) -> str:
    """glint._phase_of: the root of the running request or job becomes its running phase."""
    req = _REQ.get()
    if req is not None and req.phase is not None and parent == req.root:
        return req.phase
    job = _JOB.get()
    if job is not None and job.phase is not None and parent == job.root:
        return job.phase
    return parent


def _send_phase(owner: Any, mark: Tuple[str, float, str, Any], until: float) -> None:
    """One phase as a core.measure under the root, with the id its events already name."""
    try:
        name, at, pid, func = mark
        label = owner.framework if isinstance(owner, _Req) else f"{owner.framework} {owner.kind}"
        site = _func_site(func) if func is not None else {}
        _emit("core.measure", {"name": name, "duration_ms": round((until - at) * 1000, 2)}, {"label": label}, site, pid, owner.root)
    except Exception:
        pass


def _end_phases(owner: Any, end_t: float) -> None:
    """At the end of the request or job: the last phase goes, and nothing is a phase any more."""
    marks, owner.phase = owner.marks, None
    if marks:
        _send_phase(owner, marks[-1], end_t)


def report_in_phase(owner: Any, exc: BaseException, prefix: str) -> None:
    """Reports an exception under the phase it escaped from (the view's), although the framework
    hands it over once the next phase began."""
    saved = getattr(owner, "phase", None)
    try:
        for name, _at, pid, _fn in reversed(owner.marks):
            if name.startswith(prefix):
                owner.phase = pid
                break
    except Exception:
        pass
    try:
        report(exc)
    finally:
        try:
            owner.phase = saved
        except Exception:
            pass


def tally(component: Optional[str], queries: int = 0, ms: float = 0.0, problems: int = 0) -> None:
    """Counts a query or a problem for the component, in the running request and job."""
    try:
        for owner in (_REQ.get(), _JOB.get()):
            if owner is not None:
                row = owner.by.get(component)
                if row is None:
                    if len(owner.by) >= 64:
                        continue
                    row = owner.by[component] = [0, 0.0, 0]
                row[0] += queries
                row[1] += ms
                row[2] += problems
    except Exception:
        pass


def components(owner: Any, framework: str) -> Optional[List[Dict[str, Any]]]:
    """Up to 8 {name, queries, query_ms, problems}, busiest first; the framework's own row is
    named after it."""
    try:
        rows = sorted(owner.by.items(), key=lambda kv: (-kv[1][0], -kv[1][2], -kv[1][1]))[:8]
        out = []
        for name, (q, ms, p) in rows:
            row: Dict[str, Any] = {"name": name or framework, "queries": int(q)}
            if ms > 0:
                row["query_ms"] = round(ms, 2)
            if p:
                row["problems"] = int(p)
            out.append(row)
        return out or None
    except Exception:
        return None


# Packages that are the framework and its plumbing: an event whose first frame outside them is
# not found counts as the framework's ("Django", "Flask") and has no component.
FRAMEWORK_PACKAGES = frozenset(
    (
        "django", "asgiref", "sqlparse",
        "flask", "werkzeug", "jinja2", "markupsafe", "itsdangerous", "click", "blinker",
        "flask_sqlalchemy", "sqlalchemy",
        "starlette", "fastapi", "pydantic", "pydantic_core", "anyio", "sniffio", "h11", "httptools", "uvloop",
        "uvicorn", "gunicorn", "waitress", "hypercorn", "daphne", "watchfiles",
        "celery", "kombu", "billiard", "vine", "amqp", "rq", "redis",
        "glint", "glint_builtin", "_pytest", "pytest", "pluggy",
    )
)
_SKIP = ""  # Glint itself, the standard library, generated code: look further out
_classified: Dict[str, Optional[str]] = {}
_django_apps: Optional[List[Tuple[str, str]]] = None


def _django_app_label(path: str) -> Optional[str]:
    """The label of the installed Django app whose folder holds `path`, once apps are ready."""
    global _django_apps
    if _django_apps is None:
        apps_mod = sys.modules.get("django.apps")
        apps = getattr(apps_mod, "apps", None)
        if apps is None or not getattr(apps, "ready", False):
            return None
        found = []
        for cfg in apps.get_app_configs():
            p = getattr(cfg, "path", None)
            if p and not _origin._is_vendor(os.path.abspath(p)):
                found.append((os.path.abspath(p) + os.sep, cfg.label))
        found.sort(key=lambda t: -len(t[0]))
        _django_apps = found
    for prefix, label in _django_apps:
        if path.startswith(prefix):
            return label
    return None


def _classify(filename: str) -> Optional[str]:
    """A frame's file as a component: "app shop" (the project's own code; a Django app by its
    label), "package rest_framework" (site-packages), None for the framework, _SKIP for Glint,
    the standard library and code with no file. Cached per file."""
    c = _classified.get(filename, 0)
    if c != 0:
        return c  # type: ignore[return-value]
    cache = True
    if not filename or os.path.basename(filename).startswith("<") or _is_ours(filename):  # "<string>", even made absolute
        c = _SKIP
    else:
        path = os.path.abspath(filename)
        idx = max(path.rfind("site-packages" + os.sep), path.rfind("dist-packages" + os.sep))
        if idx >= 0:
            top = path[idx + 14 :].split(os.sep, 1)[0]
            top = top[:-3] if top.endswith(".py") else top
            c = None if top in FRAMEWORK_PACKAGES or top.startswith("_") else "package " + top
        elif path.startswith(_origin._STDLIB):
            c = _SKIP
        else:
            label = None
            if "django.apps" in sys.modules:
                label = _django_app_label(path)
                cache = _django_apps is not None
            if label is None:
                best = ""
                for entry in sys.path:
                    e = os.path.abspath(entry or ".") + os.sep
                    if path.startswith(e) and len(e) > len(best):
                        best = e
                rel = path[len(best) :] if best else os.path.basename(path)
                label = rel.split(os.sep, 1)[0]
                label = label[:-3] if label.endswith(".py") else label
            if label in FRAMEWORK_PACKAGES:  # the framework from a checkout or an editable install
                c = None
            else:
                c = "app " + label if label else "app"
    if cache and len(_classified) < 8192:
        _classified[filename] = c
    return c


def component_of(filename: str) -> Optional[str]:
    """The component of one file, None for the framework and for files of no one's."""
    try:
        c = _classify(filename)
        return c or None
    except Exception:
        return None


def where() -> Tuple[Dict[str, Any], Optional[str]]:
    """One walk up the stack for an event that is sent anyway (a query): the app's own call site,
    and the component, the first frame that is neither the framework nor Glint nor the stdlib."""
    site: Dict[str, Any] = {}
    component: Optional[str] = None
    found = False
    try:
        frame = sys._getframe(1)
        while frame is not None and (not site or not found):
            name = frame.f_code.co_filename
            if not found:
                c = _classify(name)
                if c:
                    component, found = c, True
            if not site and not _is_ours(name) and not name.startswith("<") and not _origin._is_vendor(os.path.abspath(name)):
                site = {"file": os.path.abspath(name), "line": frame.f_lineno, "fn": frame.f_code.co_name}
            frame = frame.f_back
    except Exception:
        pass
    return site, component


def exception_component(frames: Any) -> Optional[str]:
    """Whose code an exception came from: the innermost frame of the project's own code, else the
    innermost frame of a package that is not the framework (frames come innermost first). A
    library the app called (requests, a driver) is not blamed over the app line that called it."""
    package = None
    try:
        for f in frames or ():
            c = _classify(f.get("file") or "")
            if c and c.startswith("app"):
                return c
            if c and package is None:
                package = c
    except Exception:
        pass
    return package


# ---------------------------------------------------------------- requests: begin and end


BODY_MAX = 65536
_GLINT_ID = re.compile(r"^[A-Za-z0-9._:~-]{1,100}$")
_TRACEPARENT = re.compile(r"^[0-9a-f]{2}-([0-9a-f]{32})-[0-9a-f]{16}-[0-9a-f]{2}$")


def trace_of(header: Any) -> Optional[str]:
    """`00-<trace id>-<span id>-01` (W3C traceparent) -> the trace id: a page with Glint's
    browser script sends one with its own calls, which links this request's run to that page."""
    if not isinstance(header, str):
        return None
    m = _TRACEPARENT.match(header.strip().lower())
    return m.group(1) if m and m.group(1) != "0" * 32 else None


def keep_headers(req: _Req, pairs: Any) -> None:
    """Records request headers (name, value pairs) for replay, minus Glint's own replay headers,
    which name the run instead (X-Glint-Run, X-Glint-Replay-Of: glintd sends them on a replay)."""
    try:
        for k, v in pairs:
            name = str(k)
            low = name.lower()
            if low == "x-glint-run" and _GLINT_ID.match(str(v)):
                req.run = str(v)
            elif low == "x-glint-replay-of" and _GLINT_ID.match(str(v)):
                req.replay_of = str(v)
            elif not low.startswith("x-glint-"):
                req.headers[name] = str(v)
    except Exception:
        pass


def keep_body(req: _Req, chunk: Any) -> None:
    try:
        if not chunk:
            return
        req.body_bytes += len(chunk)
        room = BODY_MAX - len(req.body)
        if room > 0:
            req.body += bytes(chunk[:room])
    except Exception:
        pass


def _request_payload(req: _Req) -> Optional[Dict[str, Any]]:
    if not req.headers and not req.body:
        return None
    out: Dict[str, Any] = {"headers": req.headers}
    if req.body:
        try:
            out["body"] = bytes(req.body).decode("utf-8")
        except UnicodeDecodeError:
            import base64

            out["body"] = base64.b64encode(bytes(req.body)).decode("ascii")
            out["body_encoding"] = "base64"
        if req.body_bytes > len(req.body):
            out["body_truncated"] = True
            out["body_bytes"] = req.body_bytes
    if req.body_note:
        out["body_skipped"] = req.body_note
    return out


def _environ_headers(environ: Dict[str, Any]) -> List[Tuple[str, str]]:
    out = []
    for k, v in environ.items():
        if k.startswith("HTTP_"):
            name = k[5:]
        elif k in ("CONTENT_TYPE", "CONTENT_LENGTH") and v:
            name = k
        else:
            continue
        out.append(("-".join(w.capitalize() for w in name.split("_")), str(v)))
    return out


class _Tee:
    """wsgi.input that keeps a copy of what the app reads, for replay."""

    def __init__(self, stream: Any, req: _Req) -> None:
        self._s, self._req = stream, req

    def read(self, *a: Any) -> Any:
        b = self._s.read(*a)
        keep_body(self._req, b)
        return b

    def readline(self, *a: Any) -> Any:
        b = self._s.readline(*a)
        keep_body(self._req, b)
        return b

    def readlines(self, *a: Any) -> Any:
        lines = self._s.readlines(*a)
        for b in lines:
            keep_body(self._req, b)
        return lines

    def read1(self, *a: Any) -> Any:
        b = self._s.read1(*a)
        keep_body(self._req, b)
        return b

    def readinto(self, buf: Any) -> Any:
        n = self._s.readinto(buf)
        if n:
            keep_body(self._req, bytes(memoryview(buf)[:n]))
        return n

    def __iter__(self) -> Any:
        for b in self._s:
            keep_body(self._req, b)
            yield b

    def __getattr__(self, name: str) -> Any:
        return getattr(self._s, name)


def _wsgi_input(req: _Req, environ: Dict[str, Any]) -> None:
    """Keeps the body for replay. A small one with a length is read up front and handed to the
    app from memory, so it is kept whole whether the app reads it or not; a large or chunked one
    is copied as the app reads it. Multipart uploads are left alone."""
    try:
        stream = environ.get("wsgi.input")
        if stream is None:
            return
        if str(environ.get("CONTENT_TYPE", "")).startswith("multipart/"):
            req.body_note = "multipart"
            return
        length = int(environ.get("CONTENT_LENGTH") or 0)
        if 0 < length <= BODY_MAX:
            import io

            body = stream.read(length)
            keep_body(req, body)
            environ["wsgi.input"] = io.BytesIO(body)
        elif length > BODY_MAX or environ.get("HTTP_TRANSFER_ENCODING"):
            environ["wsgi.input"] = _Tee(stream, req)
    except Exception:
        pass


def begin(framework: str, method: str, path: str, url: str, headers: Any = None) -> Optional[_Req]:
    if not _on() or _REQ.get() is not None:
        return None
    try:
        g = _glint()
        req = _Req(framework, method, path, url)
        if headers is not None:
            keep_headers(req, headers)
        req.tokens = (g._RUN.set(req.run), g._PARENT.set(req.root), _REQ.set(req))
        g._phase_of = _phase_of
        _attach_logging()
        return req
    except Exception:
        return None


def end(req: Optional[_Req], status: Optional[int]) -> None:
    if req is None:
        return
    g = _glint()
    run_token, parent_token, req_token = req.tokens
    end_t = time.perf_counter()
    _end_phases(req, end_t)
    try:
        g._PARENT.reset(parent_token)
    except Exception:
        pass
    try:
        route = req.route or req.path
        label = f"{req.method} {route}" + (f" → {status}" if status else "") + (f" · {req.view}" if req.view else "")
        payload: Dict[str, Any] = {
            "name": label,
            "duration_ms": round((end_t - req.t0) * 1000, 1),
            "method": req.method,
            "url": req.url,
            "route": req.route,
            "view": req.view,
            "status": status,
            "queries": req.queries,
            "sql_ms": round(req.sql_ms, 2),
            "request": _request_payload(req),
            "replay_of": req.replay_of,
            "components": components(req, req.framework),
        }
        mem = _peak_memory()
        if mem:
            payload["memory_bytes"] = mem
        meta: Dict[str, Any] = {"label": req.framework}
        trace = trace_of(next((v for k, v in req.headers.items() if k.lower() == "traceparent"), None))
        if trace:
            meta["trace"] = trace
        if status is not None and status >= 500:
            meta["level"] = "error"
        site = _func_site(req.func) if req.func is not None else {}
        _emit("core.measure", {k: v for k, v in payload.items() if v is not None}, meta, site, req.root)
    except Exception:
        pass
    for var, token in ((g._RUN, run_token), (_REQ, req_token)):
        try:
            var.reset(token)
        except Exception:
            pass


def _peak_memory() -> Optional[int]:
    try:
        import resource

        rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        return int(rss if sys.platform == "darwin" else rss * 1024)
    except Exception:
        return None


def report(exc: BaseException, extra: Optional[Dict[str, Any]] = None, label: str = "uncaught") -> None:
    """Sends exc once, with the request it happened in."""
    if not _on() or exc is None:
        return
    if _already_reported(exc):
        return
    _mark_reported(exc)
    req = _REQ.get()
    job = _JOB.get()
    try:
        g = _glint()
        payload = g._exception_payload(exc, None)
        ctx: Dict[str, Any] = {}
        if req is not None:
            ctx = {"method": req.method, "url": req.url, "route": req.route, "view": req.view}
        if job is not None:
            ctx[job.kind] = job.name
            ctx[job.kind + "_id"] = job.job_id
        if extra:
            ctx.update(extra)
        component = exception_component(payload.get("frames"))
        ctx["component"] = component
        tally(component, problems=1)
        ctx = {k: v for k, v in ctx.items() if v is not None}
        if ctx:
            payload["context"] = _encode.encode(ctx)
        site: Dict[str, Any] = {}
        for f in payload.get("frames", []):
            if not f.get("vendor") and f.get("file") and not _is_ours(f["file"]):
                site = {"file": f["file"], "line": f.get("line"), "fn": f.get("fn")}
                break
        meta: Dict[str, Any] = {"level": "error", "label": req.framework if req else job.framework if job else label}
        if label == "logged":
            meta["handled"] = True  # caught and logged by the program, which went on
        _emit("core.exception", payload, meta, site)
    except Exception:
        pass


def _mark_reported(exc: Any) -> None:
    try:
        # object.__setattr__: an exception class with its own __setattr__ (a frozen dataclass)
        # is marked all the same, and nothing of the app's runs.
        object.__setattr__(exc, _MARK, True)
        return
    except Exception:
        pass
    _unmarkable.append(exc)
    del _unmarkable[:-20]


def _already_reported(exc: Any) -> bool:
    try:
        if getattr(exc, "__dict__", {}).get(_MARK):
            return True
    except Exception:
        pass
    return any(e is exc for e in _unmarkable)


# ---------------------------------------------------------------- logging


# Log records of the app (INFO and up; WARNING and up from the frameworks' own loggers) become
# core.log. Glint listens in Logger.callHandlers, not through a handler: a handler on the root
# logger would count as the app's own, so an app that never configured logging would stop printing
# its warnings (logging.lastResort) and a later logging.basicConfig() would do nothing. callHandlers
# runs only for a record its logger let through: below the logger's level, filtered out by the
# logger's filters, or from a disabled logger, nothing is sent.
_LEVELS = {logging.DEBUG: "debug", logging.INFO: "info", logging.WARNING: "warn", logging.ERROR: "error", logging.CRITICAL: "fatal"}
_QUIET = ("django.server", "werkzeug", "uvicorn.access", "glint", "urllib3", "httpx", "httpcore", "asyncio")
_FRAMEWORK_LOGGERS = ("django", "flask", "uvicorn", "fastapi", "starlette", "sqlalchemy", "celery", "kombu", "amqp", "billiard", "rq.")
_in_capture = contextvars.ContextVar("glint_in_log_capture", default=False)
# A loop that logs the same exception over and over pays for walking its stack and reading values
# at most this often per second; the rest are counted in the next report.
_EXC_PER_SECOND = 20
_exc_window = [0.0, 0, 0]  # window start, reported in it, skipped since the last report


def _capture(record: logging.LogRecord) -> None:
    if _in_capture.get():
        return
    token = _in_capture.set(True)
    try:
        if not _on():
            return
        name = record.name or ""
        levelno = record.levelno
        if not isinstance(levelno, int) or levelno < logging.INFO or name.startswith(_QUIET):
            return
        if name.startswith(_FRAMEWORK_LOGGERS) and levelno < logging.WARNING:
            return
        if name.startswith("rq.") and _rq_failed and any(i in record.getMessage() for i in _rq_failed):
            return  # RQ logs a failed job's traceback as text: already reported from inside the job
        exc = record.exc_info[1] if record.exc_info else None
        if exc is not None:
            now = time.monotonic()
            if now - _exc_window[0] >= 1.0:
                _exc_window[0], _exc_window[1] = now, 0
            if _exc_window[1] >= _EXC_PER_SECOND:
                _exc_window[2] += 1
                return
            _exc_window[1] += 1
            # once: the framework logs what it already reported. Outside a request it was caught
            # and logged by the program, which then went on: the log line says how it saw it.
            extra = {"log": record.getMessage(), "logger": name} if _REQ.get() is None else None
            if _exc_window[2]:
                extra = dict(extra or {}, skipped_since=_exc_window[2])
                _exc_window[2] = 0
            report(exc, extra, "logged")
            return
        payload: Dict[str, Any] = {"message": record.getMessage(), "logger": name}
        component = component_of(record.pathname) if record.pathname else None
        if component:
            payload["fields"] = {"component": component}
        if levelno >= logging.WARNING:
            tally(component, problems=1)
        site = {"file": os.path.abspath(record.pathname), "line": record.lineno, "fn": record.funcName} if record.pathname else {}
        meta = {"level": _LEVELS.get(levelno, "info"), "label": name}
        if levelno >= logging.ERROR:
            meta["handled"] = True  # the program logged it and went on
        _emit("core.log", payload, meta, site)
    except Exception:
        pass
    finally:
        _in_capture.reset(token)


def capture_error(record: logging.LogRecord) -> None:
    """An ERROR record outside a framework request (the global shim's log watcher). Never raises."""
    try:
        if isinstance(record.levelno, int) and record.levelno >= logging.ERROR:
            _capture(record)
    except Exception:
        pass


def _call_handlers(previous: Callable[..., None]) -> Callable[..., None]:
    def callHandlers(self: logging.Logger, record: logging.LogRecord) -> None:
        _capture(record)
        return previous(self, record)

    callHandlers._glint = True  # type: ignore[attr-defined]
    return callHandlers


_logging_attached = False


def _attach_logging() -> None:
    global _logging_attached
    if _logging_attached:
        return
    _logging_attached = True
    try:
        current = logging.Logger.callHandlers
        if not getattr(current, "_glint", False):
            logging.Logger.callHandlers = _call_handlers(current)  # type: ignore[method-assign]
    except Exception:
        pass


# ---------------------------------------------------------------- SQL


def _sql(sql: Any, params: Any, conn: str, duration_ms: float, rows: Any, error: Optional[BaseException], site: Dict[str, Any], component: Optional[str] = None) -> None:
    for owner in (_REQ.get(), _JOB.get()):
        if owner is not None:
            owner.queries += 1
            owner.sql_ms += duration_ms
    tally(component, 1, duration_ms, 1 if error is not None else 0)
    payload: Dict[str, Any] = {"sql": str(sql), "duration_ms": round(duration_ms, 3), "conn": conn}
    if component:
        payload["component"] = component
    if params:
        try:
            payload["bindings"] = _encode.encode(list(params) if isinstance(params, (list, tuple)) else params)
        except Exception:
            pass
    if isinstance(rows, int) and rows >= 0:
        payload["rows"] = rows
    meta = None
    if error is not None:
        payload["error"] = f"{type(error).__name__}: {error}"
        meta = {"level": "error"}
    _emit("sql.query", payload, meta, site)


# ---------------------------------------------------------------- Django


def _django_handler(mod: Any) -> None:
    BaseHandler = mod.BaseHandler
    if getattr(BaseHandler, "_glint", False):
        return
    BaseHandler._glint = True
    sync, async_ = BaseHandler.get_response, getattr(BaseHandler, "get_response_async", None)
    _django_phases(BaseHandler)

    def start(request: Any) -> Optional[_Req]:
        try:
            url = request.build_absolute_uri()
        except Exception:
            url = request.get_full_path()
        try:
            headers = list(request.headers.items())
        except Exception:
            headers = None
        req = begin("Django", request.method or "GET", request.path, url, headers)
        if req is not None:
            phase(req, "middleware")
            if not _django_tpl_hooked:
                _django_templates()
            if not _django_db_hooked:
                _django_db()  # connections opened before this module loaded (a test client after migrate)
        return req

    def finish(req: Optional[_Req], request: Any, response: Any) -> None:
        if req is None:
            return
        try:
            if str(request.META.get("CONTENT_TYPE", "")).startswith("multipart/"):
                req.body_note = "multipart"
            else:
                body = getattr(request, "_body", None)
                if body is None and 0 < int(request.META.get("CONTENT_LENGTH") or 0) <= BODY_MAX:
                    body = request.body
                keep_body(req, body)
        except Exception:
            pass
        try:
            rm = getattr(request, "resolver_match", None)
            if rm is not None:
                req.route = "/" + rm.route if getattr(rm, "route", None) else None
                req.view = getattr(rm, "_func_path", None) or rm.view_name
                req.func = rm.func
        except Exception:
            pass
        end(req, getattr(response, "status_code", None))

    def get_response(self: Any, request: Any) -> Any:
        req = start(request)
        response = None
        try:
            response = sync(self, request)
            return response
        finally:
            finish(req, request, response)

    BaseHandler.get_response = get_response
    if async_ is not None:

        async def get_response_async(self: Any, request: Any) -> Any:
            req = start(request)
            response = None
            try:
                response = await async_(self, request)
                return response
            finally:
                finish(req, request, response)

        BaseHandler.get_response_async = get_response_async

    from django.core import signals as core_signals
    from django.db.backends import signals as db_signals

    def on_exception(sender: Any, request: Any = None, **kw: Any) -> None:
        exc = sys.exc_info()[1]
        if exc is not None:
            req = _REQ.get()
            if req is not None and exc is req.error:
                report_in_phase(req, exc, "view ")
            else:
                report(exc)

    core_signals.got_request_exception.connect(on_exception, weak=False, dispatch_uid="glint")
    db_signals.connection_created.connect(_django_on_connection, weak=False, dispatch_uid="glint")


def _django_phases(BaseHandler: Any) -> None:
    """Django's phases: "middleware" (the request half of every middleware) until the URL resolves,
    then "view <dotted path>" until _get_response returns (the view, process_view, template
    responses), with "render <template>" from the first template rendered inside the view, then
    "response middleware". _get_response must be patched here, at import: load_middleware binds it
    into the middleware chain when the handler is made. None of these are compared by identity."""
    get, get_async = BaseHandler._get_response, getattr(BaseHandler, "_get_response_async", None)
    resolve = getattr(BaseHandler, "resolve_request", None)  # Django 3.2 and later

    def after_view() -> None:
        req = _REQ.get()
        if req is not None:
            phase(req, "response middleware")

    def failed(e: BaseException) -> None:
        # got_request_exception comes once the response phase began: on_exception reports the
        # error under the view's phase.
        req = _REQ.get()
        if req is not None:
            req.error = e

    def _get_response(self: Any, request: Any) -> Any:
        try:
            return get(self, request)
        except BaseException as e:
            failed(e)
            raise
        finally:
            after_view()

    BaseHandler._get_response = _get_response
    if get_async is not None:

        async def _get_response_async(self: Any, request: Any) -> Any:
            try:
                return await get_async(self, request)
            except BaseException as e:
                failed(e)
                raise
            finally:
                after_view()

        BaseHandler._get_response_async = _get_response_async
    if resolve is not None:

        def resolve_request(self: Any, request: Any) -> Any:
            match = resolve(self, request)
            try:
                req = _REQ.get()
                if req is not None:
                    name = getattr(match, "_func_path", None) or getattr(match, "view_name", None) or "view"
                    phase(req, "view " + str(name), getattr(match, "func", None))
            except Exception:
                pass
            return match

        BaseHandler.resolve_request = resolve_request


_django_tpl_hooked = False


def _django_templates() -> None:
    """"render <name>" starts when the view renders its first template (Template.render of the
    Django engine; includes and the templates rendered after it stay in that phase). Hooked at the
    first request that finds django.template.base loaded, so nothing is imported early."""
    global _django_tpl_hooked
    base = sys.modules.get("django.template.base")
    if base is None:
        return
    _django_tpl_hooked = True
    try:
        Template = base.Template
        if getattr(Template, "_glint", False):
            return
        Template._glint = True
        render = Template.render

        def patched_render(self: Any, *a: Any, **k: Any) -> Any:
            try:
                req = _REQ.get()
                if req is not None and in_phase(req, "view "):
                    phase(req, "render " + str(getattr(self, "name", None) or "template"))
            except Exception:
                pass
            return render(self, *a, **k)

        Template.render = patched_render
    except Exception:
        pass


def _django_on_connection(sender: Any, connection: Any, **kw: Any) -> None:
    wrappers = getattr(connection, "execute_wrappers", None)
    if isinstance(wrappers, list) and _django_sql not in wrappers:
        wrappers.append(_django_sql)


_django_db_hooked = False


def _django_db() -> None:
    """Django's SQL where no request handler loads (a Celery or RQ worker of a Django project):
    the connections open now and every one opened later."""
    global _django_db_hooked
    if _django_db_hooked:
        return
    try:
        from django.db import connections
        from django.db.backends import signals as db_signals

        db_signals.connection_created.connect(_django_on_connection, weak=False, dispatch_uid="glint")
        try:
            opened = connections.all(initialized_only=True)
        except TypeError:  # Django before 4.1
            opened = connections.all()
        for conn in opened:
            _django_on_connection(None, conn)
        _django_db_hooked = True
    except Exception:
        pass  # settings not configured yet: the next task tries again


def _django_sql(execute: Callable, sql: Any, params: Any, many: bool, context: Dict[str, Any]) -> Any:
    if not _on():
        return execute(sql, params, many, context)
    site, component = where()
    t0 = time.perf_counter()
    error = None
    try:
        return execute(sql, params, many, context)
    except Exception as e:
        error = e
        raise
    finally:
        try:
            cursor = context.get("cursor")
            conn = context.get("connection")
            _sql(sql, None if many else params, getattr(conn, "alias", "default"), (time.perf_counter() - t0) * 1000, getattr(cursor, "rowcount", None), error, site, component)
        except Exception:
            pass


# ---------------------------------------------------------------- Flask


def _flask(mod: Any) -> None:
    Flask = mod.Flask
    if getattr(Flask, "_glint", False):
        return
    Flask._glint = True
    wsgi_app, full_dispatch, handle_exception = Flask.wsgi_app, Flask.full_dispatch_request, Flask.handle_exception
    _flask_phases(mod, Flask)

    def patched_wsgi_app(self: Any, environ: Dict[str, Any], start_response: Callable) -> Any:
        path = environ.get("PATH_INFO", "/")
        query = environ.get("QUERY_STRING")
        url = f"{environ.get('wsgi.url_scheme', 'http')}://{environ.get('HTTP_HOST', '')}{path}" + (f"?{query}" if query else "")
        req = begin("Flask", environ.get("REQUEST_METHOD", "GET"), path, url, _environ_headers(environ))
        if req is None:
            return wsgi_app(self, environ, start_response)
        status: List[Optional[int]] = [None]
        _wsgi_input(req, environ)
        phase(req, "before request")

        def sr(st: str, headers: Any, exc_info: Any = None) -> Any:
            try:
                status[0] = int(st.split(" ", 1)[0])
            except Exception:
                pass
            return start_response(st, headers, exc_info) if exc_info is not None else start_response(st, headers)

        try:
            return wsgi_app(self, environ, sr)
        finally:
            end(req, status[0])

    def patched_full_dispatch(self: Any) -> Any:
        try:
            from flask import request

            req = _REQ.get()
            if req is not None and request.url_rule is not None:
                req.route = request.url_rule.rule
                req.view = request.endpoint
                req.func = self.view_functions.get(request.endpoint)
        except Exception:
            pass
        return full_dispatch(self)

    def patched_handle_exception(self: Any, e: BaseException) -> Any:
        req = _REQ.get()
        if req is not None and e is req.error:
            report_in_phase(req, e, "view ")
        else:
            report(e)
        return handle_exception(self, e)

    Flask.wsgi_app = patched_wsgi_app
    Flask.full_dispatch_request = patched_full_dispatch
    Flask.handle_exception = patched_handle_exception


def _flask_phases(mod: Any, Flask: Any) -> None:
    """Flask's phases: "before request" (request context, request_started, before_request
    functions), "view <endpoint>" (dispatch_request), "render <template>" from the
    before_render_template signal, "after request" (after_request functions, the response), and
    "teardown". dispatch_request and do_teardown_request are methods of the app, never compared by
    identity; the template mark is a signal receiver."""
    dispatch, teardown = Flask.dispatch_request, Flask.do_teardown_request

    def patched_dispatch(self: Any, *a: Any, **k: Any) -> Any:
        req = _REQ.get()
        if req is not None:
            try:
                from flask import request

                phase(req, "view " + str(request.endpoint or request.path), self.view_functions.get(request.endpoint))
            except Exception:
                pass
        try:
            return dispatch(self, *a, **k)
        except BaseException as e:
            if req is not None:
                req.error = e  # handle_exception reports it under this phase
            raise
        finally:
            if req is not None:
                phase(req, "after request")

    def patched_teardown(self: Any, *a: Any, **k: Any) -> Any:
        req = _REQ.get()
        if req is not None:
            phase(req, "teardown")
        return teardown(self, *a, **k)

    Flask.dispatch_request = patched_dispatch
    Flask.do_teardown_request = patched_teardown

    def before_render(sender: Any, template: Any = None, context: Any = None, **kw: Any) -> None:
        try:
            req = _REQ.get()
            if req is not None and in_phase(req, "view "):
                phase(req, "render " + str(getattr(template, "name", None) or "template"))
        except Exception:
            pass

    try:
        signal = getattr(mod, "before_render_template", None) or mod.signals.before_render_template
        signal.connect(before_render, weak=False)
    except Exception:
        pass


# ---------------------------------------------------------------- FastAPI and Starlette


def _starlette(mod: Any) -> None:
    Starlette = mod.Starlette
    if getattr(Starlette, "_glint", False):
        return
    Starlette._glint = True
    call = Starlette.__call__
    _starlette_phases()

    async def patched_call(self: Any, scope: Dict[str, Any], receive: Callable, send: Callable) -> None:
        if scope.get("type") != "http" or _REQ.get() is not None:
            return await call(self, scope, receive, send)
        path = scope.get("path", "/")
        query = scope.get("query_string", b"").decode("latin-1")
        host = next((v.decode("latin-1") for k, v in scope.get("headers", []) if k == b"host"), "")
        url = f"{scope.get('scheme', 'http')}://{host}{path}" + (f"?{query}" if query else "")
        framework = "FastAPI" if any(c.__name__ == "FastAPI" for c in type(self).__mro__) else "Starlette"
        headers = [(k.decode("latin-1"), v.decode("latin-1")) for k, v in scope.get("headers", [])]
        req = begin(framework, scope.get("method", "GET"), path, url, headers)
        if req is None:
            return await call(self, scope, receive, send)
        status: List[Optional[int]] = [None]
        phase(req, "middleware")
        if not _fastapi_hooked:
            _fastapi_dependencies()

        async def rcv() -> Dict[str, Any]:
            message = await receive()
            if message.get("type") == "http.request":
                keep_body(req, message.get("body"))
            return message

        async def snd(message: Dict[str, Any]) -> None:
            if message.get("type") == "http.response.start":
                status[0] = message.get("status")
                phase(req, "response")
            await send(message)

        try:
            await call(self, scope, rcv, snd)
        except Exception as e:
            if e is req.error:
                report_in_phase(req, e, "endpoint ")
            else:
                report(e)
            if status[0] is None:
                status[0] = 500
            raise
        finally:
            try:
                route = scope.get("route")
                req.route = getattr(route, "path", None) or getattr(route, "path_format", None)
                endpoint = scope.get("endpoint") or getattr(route, "endpoint", None)
                if endpoint is not None:
                    req.view = _func_name(endpoint)
                    req.func = endpoint
            except Exception:
                pass
            if not req.body_bytes and any(k.lower() == "content-length" and v not in ("", "0") for k, v in headers):
                req.body_note = "not read by the app"
            end(req, status[0])

    Starlette.__call__ = patched_call


def _starlette_phases() -> None:
    """Starlette and FastAPI phases: "middleware" until a route handles the request, "endpoint
    <function>" (FastAPI: "dependencies" first when the route has any), "response" from the first
    byte of the response. Route.handle is a method, never compared by identity."""
    routing = sys.modules.get("starlette.routing")
    Route = getattr(routing, "Route", None)
    if Route is None or getattr(Route, "_glint", False):
        return
    Route._glint = True
    handle = Route.handle

    async def patched_handle(self: Any, scope: Any, receive: Any, send: Any) -> Any:
        req = _REQ.get()
        if req is not None:
            try:
                endpoint = getattr(self, "endpoint", None)
                name = "endpoint " + str(_func_name(endpoint) or getattr(self, "path", "") or "route")
                deps = getattr(getattr(self, "dependant", None), "dependencies", None)
                phase(req, "dependencies" if deps else name, endpoint)
            except Exception:
                pass
        try:
            return await handle(self, scope, receive, send)
        except BaseException as e:
            if req is not None:
                req.error = e  # reported under the endpoint's phase once it reaches Starlette.__call__
            raise

    Route.handle = patched_handle


_fastapi_hooked = False


def _fastapi_dependencies() -> None:
    """FastAPI: the endpoint phase starts when its dependencies are solved (fastapi.routing calls
    solve_dependencies by its module-level name, so the module attribute is replaced; FastAPI's
    own recursion into sub-dependencies is left alone). Hooked at the first request."""
    global _fastapi_hooked
    routing = sys.modules.get("fastapi.routing")
    if routing is None:
        return
    _fastapi_hooked = True
    try:
        solve = getattr(routing, "solve_dependencies", None)
        if solve is None or getattr(solve, "_glint", False):
            return

        async def solve_dependencies(*a: Any, **k: Any) -> Any:
            try:
                return await solve(*a, **k)
            finally:
                try:
                    req = _REQ.get()
                    if req is not None and in_phase(req, "dependencies"):
                        endpoint = req.marks[-1][3]  # the route's endpoint, kept by Route.handle
                        phase(req, "endpoint " + str(_func_name(endpoint) or "route"), endpoint)
                except Exception:
                    pass

        solve_dependencies._glint = True  # type: ignore[attr-defined]
        routing.solve_dependencies = solve_dependencies
    except Exception:
        pass


# ---------------------------------------------------------------- SQLAlchemy


def _sqlalchemy(mod: Any) -> None:
    from sqlalchemy import event
    from sqlalchemy.engine import Engine

    if getattr(Engine, "_glint", False):
        return
    Engine._glint = True

    def before(conn: Any, cursor: Any, statement: Any, parameters: Any, context: Any, executemany: bool) -> None:
        if context is not None:
            context._glint = (time.perf_counter(),) + where()

    def after(conn: Any, cursor: Any, statement: Any, parameters: Any, context: Any, executemany: bool) -> None:
        if not _on():
            return
        t0, site, component = getattr(context, "_glint", (time.perf_counter(), {}, None))
        _sql(statement, None if executemany else parameters, _sa_name(conn), (time.perf_counter() - t0) * 1000, getattr(cursor, "rowcount", None), None, site, component)

    def failed(exc_context: Any) -> None:
        if not _on():
            return
        ctx = getattr(exc_context, "execution_context", None)
        t0, site, component = getattr(ctx, "_glint", None) or ((time.perf_counter(),) + where())
        _sql(exc_context.statement or "", exc_context.parameters, _sa_name(exc_context.connection), (time.perf_counter() - t0) * 1000, None, exc_context.original_exception, site, component)

    event.listen(Engine, "before_cursor_execute", before)
    event.listen(Engine, "after_cursor_execute", after)
    event.listen(Engine, "handle_error", failed)


def _sa_name(conn: Any) -> str:
    try:
        return conn.engine.url.get_backend_name()
    except Exception:
        return "sqlalchemy"


# ---------------------------------------------------------------- outgoing HTTP


def _refused_locally(url: str, error: BaseException) -> bool:
    seen = 0
    e: Optional[BaseException] = error
    refused = False
    while e is not None and seen < 8:
        if isinstance(e, ConnectionRefusedError) or "Connection refused" in str(e) or "ECONNREFUSED" in str(e):
            refused = True
            break
        e = e.__cause__ or e.__context__
        seen += 1
    if not refused:
        return False
    try:
        from urllib.parse import urlsplit

        host = (urlsplit(url).hostname or "").strip("[]")
        return host in ("localhost", "::1") or host.startswith("127.") or host.endswith(".localhost")
    except Exception:
        return False


def _http_failed(method: str, url: str, status: Optional[int], error: Optional[BaseException], duration_ms: float, body: Optional[str] = None) -> None:
    if not _on():
        return
    try:
        if url.startswith(_config.settings.url.rstrip("/")):
            return  # Glint's own traffic
        payload: Dict[str, Any] = {"method": method.upper(), "url": url, "duration_ms": round(duration_ms, 1)}
        if status is not None:
            payload["status"] = status
        if error is not None:
            payload["error"] = f"{type(error).__name__}: {error}"
        if body:
            payload["body"] = body[:2000]
        # Nothing listening on this machine yet (a script polling a server that is still booting)
        # is not a program failure: a warning, so problems, hooks and the status line skip it.
        refused = error is not None and _refused_locally(url, error)
        if refused:
            payload["refused"] = True
        level = "error" if (error is not None and not refused) or (status or 0) >= 500 else "warn"
        _emit("http.request", payload, {"level": level, "label": "HTTP client"})
    except Exception:
        pass


def _requests(mod: Any) -> None:
    Session = mod.Session
    if getattr(Session, "_glint", False):
        return
    Session._glint = True
    send = Session.send

    def patched_send(self: Any, request: Any, **kw: Any) -> Any:
        t0 = time.perf_counter()
        try:
            res = send(self, request, **kw)
        except Exception as e:
            _http_failed(request.method or "GET", request.url or "", None, e, (time.perf_counter() - t0) * 1000)
            raise
        if res.status_code >= 400:
            body = None
            try:
                if not kw.get("stream"):
                    body = res.text
            except Exception:
                pass
            _http_failed(request.method or "GET", request.url or "", res.status_code, None, (time.perf_counter() - t0) * 1000, body)
        return res

    Session.send = patched_send


def _httpx(mod: Any) -> None:
    Client, AsyncClient = mod.Client, mod.AsyncClient
    if getattr(Client, "_glint", False):
        return
    Client._glint = True
    send, asend = Client.send, AsyncClient.send

    def patched_send(self: Any, request: Any, **kw: Any) -> Any:
        t0 = time.perf_counter()
        try:
            res = send(self, request, **kw)
        except Exception as e:
            _http_failed(request.method, str(request.url), None, e, (time.perf_counter() - t0) * 1000)
            raise
        if res.status_code >= 400:
            _http_failed(request.method, str(request.url), res.status_code, None, (time.perf_counter() - t0) * 1000)
        return res

    async def patched_asend(self: Any, request: Any, **kw: Any) -> Any:
        t0 = time.perf_counter()
        try:
            res = await asend(self, request, **kw)
        except Exception as e:
            _http_failed(request.method, str(request.url), None, e, (time.perf_counter() - t0) * 1000)
            raise
        if res.status_code >= 400:
            _http_failed(request.method, str(request.url), res.status_code, None, (time.perf_counter() - t0) * 1000)
        return res

    Client.send = patched_send
    AsyncClient.send = patched_asend


# ---------------------------------------------------------------- jobs: Celery tasks, RQ jobs


def begin_job(framework: str, kind: str, name: str, job_id: Any, info: Dict[str, Any], func: Any) -> Optional[_Job]:
    """Starts a task or job. A worker runs many: each is a run of its own. One run inline inside a
    request or another job (Celery's eager mode, an RQ queue with is_async=False) nests under it
    instead, like a sync Laravel job inside a request."""
    if not _on():
        return None
    try:
        g = _glint()
        job = _Job(framework, kind, name, job_id, info, func)
        job.nested = _REQ.get() is not None or _JOB.get() is not None
        run_token = None if job.nested else g._RUN.set(job.run)
        job.tokens = (run_token, g._PARENT.set(job.root), _JOB.set(job))
        g._phase_of = _phase_of
        _attach_logging()
        if "django.db" in sys.modules:
            _django_db()
        return job
    except Exception:
        return None


def end_job(job: Optional[_Job], status: str) -> None:
    """Sends the root of a task or job: "task shop.tasks.send_mail → failed"."""
    if job is None:
        return
    g = _glint()
    run_token, parent_token, job_token = job.tokens
    end_t = time.perf_counter()
    _end_phases(job, end_t)
    _reset(g._PARENT, parent_token)
    try:
        failed = job.failed or status == "failed"
        name = f"{job.kind} {job.name}" + (f" → {status}" if failed or status == "retry" else "")
        payload: Dict[str, Any] = {
            "name": name,
            "duration_ms": round((end_t - job.t0) * 1000, 1),
            job.kind: job.name,
            "id": job.job_id,
            "status": "failed" if failed else status,
            "queries": job.queries,
            "sql_ms": round(job.sql_ms, 2),
            "components": components(job, job.framework),
        }
        for k, v in job.info.items():
            if v is not None and v != () and v != {}:
                try:
                    payload[k] = _encode.encode(v) if k in ("args", "kwargs") else v
                except Exception:
                    pass
        mem = _peak_memory()
        if mem:
            payload["memory_bytes"] = mem
        meta: Dict[str, Any] = {"label": f"{job.framework} {job.kind}"}
        if failed:
            meta["level"] = "error"
        site = _func_site(job.func) if job.func is not None else {}
        _emit("core.measure", {k: v for k, v in payload.items() if v is not None}, meta, site, job.root)
    except Exception:
        pass
    _reset(_JOB, job_token)
    if run_token is not None:
        _reset(g._RUN, run_token)
        # A worker can end the process right after a job (RQ's work horse calls os._exit, Celery's
        # pool replaces children), so what the job sent goes now. Bounded, and at once when glintd
        # is down.
        try:
            _transport.flush(1.0)
        except Exception:
            pass


def _reset(var: "contextvars.ContextVar[Any]", token: Any) -> None:
    try:
        var.reset(token)
    except Exception:
        # ended in another context than it began (a signal sent elsewhere): put the old value back
        try:
            if token.old_value is not contextvars.Token.MISSING:
                var.set(token.old_value)
        except Exception:
            pass


def _celery(signals: Any) -> None:
    """celery.signals: task_prerun, task_failure and task_postrun are sent by the worker process
    (or thread, or greenlet) that runs the task, around it."""
    if getattr(signals, "_glint", False):
        return
    signals._glint = True
    running: Dict[Any, _Job] = {}

    def prerun(sender: Any = None, task_id: Any = None, task: Any = None, args: Any = None, kwargs: Any = None, **kw: Any) -> None:
        try:
            t = task if task is not None else sender
            request = getattr(t, "request", None)
            delivery = getattr(request, "delivery_info", None) or {}
            info = {
                "queue": delivery.get("routing_key") if isinstance(delivery, dict) else None,
                "retries": getattr(request, "retries", None) or None,
                "eager": True if getattr(request, "is_eager", False) is True else None,
                "args": tuple(args) if isinstance(args, (list, tuple)) else args,
                "kwargs": kwargs,
            }
            job = begin_job("Celery", "task", str(getattr(t, "name", None) or "task"), task_id, info, getattr(t, "run", None))
            if job is not None:
                running[task_id] = job
                if len(running) > 1000:  # postruns that never came: keep it small
                    running.pop(next(iter(running)), None)
        except Exception:
            pass

    def failure(sender: Any = None, task_id: Any = None, exception: Any = None, **kw: Any) -> None:
        try:
            job = running.get(task_id)
            if job is not None:
                job.failed = True
            if isinstance(exception, BaseException):
                # inside the task, before the worker logs it (that log line is then the same error)
                report(exception, None if job is not None else {"task": getattr(sender, "name", None), "task_id": task_id}, "Celery")
        except Exception:
            pass

    def postrun(sender: Any = None, task_id: Any = None, state: Any = None, **kw: Any) -> None:
        try:
            job = running.pop(task_id, None)
            state = str(state or "").upper()
            end_job(job, {"SUCCESS": "done", "FAILURE": "failed", "RETRY": "retry"}.get(state, state.lower() or "done"))
        except Exception:
            pass

    signals.task_prerun.connect(prerun, weak=False, dispatch_uid="glint")
    signals.task_failure.connect(failure, weak=False, dispatch_uid="glint")
    signals.task_postrun.connect(postrun, weak=False, dispatch_uid="glint")


_rq_failed: List[str] = []  # ids of the last jobs that raised


def _rq(mod: Any) -> None:
    """rq.job: Job.perform runs the job's function, in the work horse of a Worker, in a
    SimpleWorker, or inline for a queue with is_async=False."""
    Job = mod.Job
    if getattr(Job, "_glint", False):
        return
    Job._glint = True
    perform = Job.perform

    def patched_perform(self: Any, *a: Any, **k: Any) -> Any:
        job = None
        try:
            func = None
            try:
                func = self.func
            except Exception:
                pass
            info = {"queue": getattr(self, "origin", None), "args": tuple(self.args or ()), "kwargs": self.kwargs}
            job = begin_job("RQ", "job", str(getattr(self, "func_name", None) or "job"), getattr(self, "id", None), info, func)
        except Exception:
            pass
        status = "done"
        try:
            return perform(self, *a, **k)
        except BaseException as e:
            if isinstance(e, Exception):  # a timeout is one; a stop request or Ctrl-C is not
                status = "failed"
                report(e, None, "RQ")
                if job is not None and job.job_id:
                    _rq_failed.append(job.job_id)
                    del _rq_failed[:-20]
            raise
        finally:
            end_job(job, status)

    Job.perform = patched_perform


# ---------------------------------------------------------------- entry point

WATCH: Dict[str, Callable[[Any], None]] = {
    "django.core.handlers.base": _django_handler,
    "flask": _flask,
    "starlette.applications": _starlette,
    "sqlalchemy": _sqlalchemy,
    "requests": _requests,
    "httpx": _httpx,
    "celery.signals": _celery,
    "rq.job": _rq,
}


def patch(name: str, module: Any) -> None:
    """Called once a watched module has been imported. Never raises."""
    fn = WATCH.get(name)
    if fn is None or not _on():
        return
    try:
        fn(module)
    except Exception:
        pass
