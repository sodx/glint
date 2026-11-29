# Written by `glint install`: glint() as a builtin in every Python on this machine, and uncaught
# exceptions reported to Glint without any code. Off in production like the SDK.
# Lazy: nothing is imported until glint is used, and a project's own `glint` package wins.
import builtins as _b
import sys as _sys

_SDK = "__GLINT_SDK__"


def _load():
    try:
        import glint as m
    except ImportError:
        if _SDK not in _sys.path:
            _sys.path.append(_SDK)
        import glint as m
    try:  # this file is not the caller: report the line that called glint()
        o = m._origin
        inner = o._in_package
        o._in_package = lambda f: f == __file__ or inner(f)
    except Exception:
        pass
    _b.glint = m.glint
    return m.glint


class _Lazy:
    def __call__(self, *a, **k):
        return _load()(*a, **k)

    def __getattr__(self, name):
        return getattr(_load(), name)

    def __repr__(self):
        return "<glint (loads on first use)>"


if not hasattr(_b, "glint"):
    _b.glint = _Lazy()


# Uncaught exceptions, in the main thread and in other threads: report, then let Python print the
# traceback and exit exactly as before. Ctrl-C and sys.exit() are not failures. Exit is not
# delayed: when this process already found glintd unreachable nothing is imported or sent, and the
# flush waits only while events are actually being delivered (a few hundred ms when glintd stalls).
def _report(exc):
    if isinstance(exc, (KeyboardInterrupt, SystemExit)):
        return
    try:
        t = getattr(_sys.modules.get("glint"), "_transport", None)
        if t is not None and getattr(t, "is_down", lambda: False)():
            return
        g = _load()
        g.exception(exc).label("uncaught")
        t = getattr(_sys.modules.get("glint"), "_transport", None)
        if t is not None and hasattr(t, "flush_at_exit"):
            t.flush_at_exit()
        else:  # an older SDK
            g.flush(0.3)
    except Exception:
        pass


_prev_hook = _sys.excepthook


def _excepthook(t, v, tb):
    _report(v)
    _prev_hook(t, v, tb)


_sys.excepthook = _excepthook

try:
    import threading as _threading

    _prev_thread_hook = _threading.excepthook

    def _thread_hook(args):
        _report(args.exc_value)
        _prev_thread_hook(args)

    _threading.excepthook = _thread_hook
except Exception:
    pass


# Frameworks, with no code: when Django, Flask, FastAPI/Starlette, SQLAlchemy, requests, httpx,
# Celery or RQ is imported, Glint hooks in (glint/_frameworks.py): a run per request and per worker
# task or job, SQL with the app line behind it, exceptions with their request or task, failed
# outgoing calls. Other imports pass straight through.
_WATCH = ("django.core.handlers.base", "flask", "starlette.applications", "sqlalchemy", "requests", "httpx", "celery.signals", "rq.job", "logging")
# Test runners, with no plugin or flag: pytest gets Glint's plugin, unittest's results report their
# failures (glint/_tests.py). One event per failing test and one summary per run.
_TESTS = ("_pytest.config", "unittest.result")


# Errors a program catches and logs (logger.exception(...), logger.error(..., exc_info=True), any
# ERROR record) are failures too: a nightly job that logs and continues never crashes, so the
# excepthook above never sees it. Watched through the log record factory, not a handler (a handler
# on the root logger would change what the program prints). Below ERROR nothing is imported; in a
# framework request glint/_frameworks.py records INFO and up itself.
def _watch_logging(logging):
    try:
        prev = logging.getLogRecordFactory()
        if getattr(prev, "_glint_errors", False):
            return

        def factory(*a, **k):
            record = prev(*a, **k)
            try:
                if record.levelno >= 40:
                    fw = _sys.modules.get("glint._frameworks")
                    if fw is None or not getattr(fw, "_logging_attached", False):
                        t = getattr(_sys.modules.get("glint"), "_transport", None)
                        if t is None or not getattr(t, "is_down", lambda: False)():
                            _load()
                            from glint import _frameworks

                            _frameworks.capture_error(record)
            except Exception:
                pass
            return record

        factory._glint_errors = True
        logging.setLogRecordFactory(factory)
    except Exception:
        pass


class _Loader:
    def __init__(self, loader, name):
        self._loader = loader
        self._name = name

    def create_module(self, spec):
        return self._loader.create_module(spec)

    def exec_module(self, module):
        self._loader.exec_module(module)
        if self._name == "logging":
            _watch_logging(module)
            return
        if self._name in _TESTS:
            try:
                _load()
                from glint import _tests

                _tests.patch(self._name, module)
            except Exception:
                pass
            return
        try:
            _load()
            from glint import _frameworks

            _frameworks.patch(self._name, module)
        except Exception:
            pass

    def __getattr__(self, name):
        return getattr(self._loader, name)


class _Finder:
    _busy = set()

    def find_spec(self, name, path=None, target=None):
        if (name not in _WATCH and name not in _TESTS) or name in self._busy:
            return None
        self._busy.add(name)
        try:
            for finder in _sys.meta_path:
                if finder is self or not hasattr(finder, "find_spec"):
                    continue
                spec = finder.find_spec(name, path, target)
                if spec is not None:
                    if spec.loader is not None and hasattr(spec.loader, "exec_module"):
                        spec.loader = _Loader(spec.loader, name)
                    return spec
            return None
        except Exception:
            return None
        finally:
            self._busy.discard(name)


try:
    import os as _os

    if _os.environ.get("GLINT_FRAMEWORKS", "").strip().lower() not in ("0", "off", "false", "no"):
        _sys.meta_path.insert(0, _Finder())
        if "logging" in _sys.modules:  # imported before this file ran
            _watch_logging(_sys.modules["logging"])
except Exception:
    pass
