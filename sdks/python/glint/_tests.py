"""Test runners, with no code: the global shim (glint_builtin.py) calls patch() when pytest or
unittest loads, and Glint records what the runner already knows.

- every failing test becomes a core.exception labelled "test failed": the test's name, file:line
  of the failing assertion, expected and actual when the runner compared two values, the error and
  its stack (`payload.test` holds the test's own fields);
- the whole run ends with one root core.measure, "pytest: 2 failed, 41 passed in 3.2 s", holding
  the counts. Passing tests are not sent one by one.

Every process of one test run (pytest-xdist workers, servers a test starts) shares one Glint run:
the runner sets GLINT_RUN for its children. Never raises; the runner's output and exit code stay as
they were.
"""

from __future__ import annotations

import os
import re
import threading
import time
from typing import Any, Dict, List, Optional, Tuple

from . import _config, _encode

_LABEL = "test failed"


def _glint() -> Any:
    import glint

    return glint


def _on() -> bool:
    v = os.environ.get("GLINT_TESTS", os.environ.get("GLINT_FRAMEWORKS", "")).strip().lower()
    return _config.settings.enabled and v not in ("0", "off", "false", "no")


def share_run() -> None:
    """Children of this process (workers, servers a test starts) report into its run."""
    try:
        g = _glint()
        os.environ.setdefault("GLINT_RUN", g._RUN.get())
    except Exception:
        pass


# ---------------------------------------------------------------- expected and actual

# `assert total == 42` fails as "assert 41 == 42"; unittest's assertEqual(first, second) as
# "41 != 42". The left side is what the code produced, the right side what the test expected.
_ASSERT = re.compile(r"^assert (.+?) (==|!=|<=|>=|<|>|is not|is|not in|in) (.+)$")
_UNITTEST = re.compile(r"^(.+?) (!=|==) (.+?)(?: : .*)?$")


def _sides(message: str) -> Tuple[Optional[str], Optional[str]]:
    first = next((ln.strip() for ln in message.splitlines() if ln.strip()), "")
    m = _ASSERT.match(first)
    if m and m.group(2) == "==":
        return m.group(3), m.group(1)
    m = _UNITTEST.match(first)
    if m and m.group(2) == "!=" and len(first) < 400:
        return m.group(3), m.group(1)
    return None, None


def _site(frames: List[Dict[str, Any]], fallback: Dict[str, Any]) -> Dict[str, Any]:
    """Where it failed: the innermost frame of the project's own code (a helper the test called, or
    the assertion line itself), else the test."""
    from . import _frameworks

    for f in frames:
        file = f.get("file")
        if file and not f.get("vendor") and not _frameworks._is_ours(file) and not file.startswith("<"):
            return {"file": file, "line": f.get("line"), "fn": f.get("fn")}
    return fallback


def send_failure(
    runner: str,
    name: str,
    exc: Optional[BaseException],
    text: str,
    where: Dict[str, Any],
    compared: Optional[Tuple[Any, Any]] = None,
    phase: Optional[str] = None,
) -> None:
    """One failing test. `where` is the test's own file and line; `compared` is (expected, actual)
    when the runner saw the two values. Never raises."""
    if not _on():
        return
    try:
        g = _glint()
        if exc is not None:
            payload = g._exception_payload(exc, None)
        else:
            first = next((ln for ln in text.splitlines() if ln.strip()), "test failed")
            payload = {"class": "TestFailure", "message": first.strip()[:2000], "frames": []}
        if not payload.get("message") and text:
            payload["message"] = text.strip().splitlines()[0][:2000]
        test: Dict[str, Any] = {"name": name, "runner": runner}
        test.update({k: v for k, v in where.items() if k in ("file", "line") and v is not None})
        # the failing line inside the test (the assertion), when the stack passes through it
        hit = next((f for f in payload.get("frames") or [] if where.get("file") and f.get("file") == where.get("file") and f.get("line")), None)
        if hit is not None:
            test["line"] = hit["line"]
        if phase and phase != "call":
            test["phase"] = phase
        if compared is not None:
            test["expected"] = _encode.encode(compared[0])
            test["actual"] = _encode.encode(compared[1])
        else:
            exp, act = _sides(str(payload.get("message", "")))
            if exp is not None:
                test["expected"], test["actual"] = exp, act
        payload["test"] = test
        site = _site(payload.get("frames") or [], {"file": where.get("file"), "line": where.get("line"), "fn": name.split("::")[-1]})
        g._emit("core.exception", payload, {"level": "error", "label": _LABEL}, site)
    except Exception:
        pass


def send_summary(runner: str, counts: Dict[str, int], seconds: float, site: Optional[Dict[str, Any]] = None) -> None:
    """The run's one summary, sent last so it names the run. Never raises."""
    if not _on():
        return
    try:
        g = _glint()
        parts = [f"{counts[k]} {k}" for k in ("failed", "errors", "passed", "skipped") if counts.get(k)]
        name = f"{runner}: {', '.join(parts) or 'no tests'} in {seconds:.1f} s"
        payload = {"name": name, "duration_ms": round(seconds * 1000, 3), "test": {"runner": runner, **{k: int(v) for k, v in counts.items()}}}
        # A root measure (no parent): the run is named after it. No error level: the failing
        # tests are the failures, the summary is not one more.
        token = g._PARENT.set(None)
        try:
            g._emit("core.measure", payload, None, site or {})
        finally:
            g._PARENT.reset(token)
        g.flush(1.0)
    except Exception:
        pass


# ---------------------------------------------------------------- pytest


class PytestPlugin:
    """Registered on every pytest Config (see _patch_pytest). Hook names are pytest's own."""

    def __init__(self) -> None:
        self.counts: Dict[str, int] = {"failed": 0, "errors": 0, "passed": 0, "skipped": 0}
        self.start = time.monotonic()
        self.local = threading.local()
        self.worker = False
        self.sent = False

    def pytest_configure(self, config: Any) -> None:
        self.worker = hasattr(config, "workerinput")  # a pytest-xdist worker: its controller sums up
        self.start = time.monotonic()
        share_run()

    def pytest_assertrepr_compare(self, config: Any, op: str, left: Any, right: Any) -> None:
        # Asked only for an assertion that failed: keep both sides for the report. Returns nothing,
        # so pytest explains the difference as it always does.
        if op == "==":
            self.local.compared = (right, left)
        return None

    def pytest_runtest_makereport(self, item: Any, call: Any) -> None:
        try:
            if call.excinfo is None or call.when not in ("setup", "call", "teardown"):
                self.local.compared = None
                return
            exc = call.excinfo.value
            if call.excinfo.errisinstance(_skip_types()):
                return
            path, line, _ = item.location
            file = os.path.abspath(os.path.join(str(item.config.rootpath), path)) if path else None
            if hasattr(item, "_obj") and hasattr(item._obj, "__code__"):
                file = item._obj.__code__.co_filename
                line = item._obj.__code__.co_firstlineno - 1
            if call.when == "call" and item.get_closest_marker("xfail") is not None:
                return
            compared = getattr(self.local, "compared", None) if call.when == "call" else None
            self.local.compared = None
            send_failure("pytest", item.nodeid, exc, "", {"file": file, "line": (line + 1) if isinstance(line, int) else None}, compared, call.when)
        except Exception:
            pass

    def pytest_runtest_logreport(self, report: Any) -> None:
        try:
            if getattr(report, "wasxfail", None) is not None:
                self.counts["skipped" if report.skipped else "passed"] += 1
                return
            if report.when == "call":
                key = "passed" if report.passed else "failed" if report.failed else "skipped"
                self.counts[key] += 1
            elif report.failed:
                self.counts["errors"] += 1
            elif report.when == "setup" and report.skipped:
                self.counts["skipped"] += 1
        except Exception:
            pass

    def pytest_collectreport(self, report: Any) -> None:
        # a test file that does not even import: the run's own failure
        try:
            if report.failed and not self.worker:
                self.counts["errors"] += 1
                text = str(report.longrepr)
                send_failure("pytest", f"collecting {report.nodeid}", None, _last_error_line(text) or text, {"file": os.path.abspath(report.nodeid.split("::")[0]) if report.nodeid else None}, None, "collect")
        except Exception:
            pass

    def pytest_sessionfinish(self, session: Any, exitstatus: Any) -> None:
        if self.worker or self.sent:
            return
        self.sent = True
        send_summary("pytest", self.counts, time.monotonic() - self.start)


def _last_error_line(text: str) -> str:
    lines = [ln[2:] if ln.startswith("E ") else ln for ln in text.splitlines() if ln.startswith("E ")]
    return next((ln.strip() for ln in lines if ln.strip()), "")


def _skip_types() -> Tuple[type, ...]:
    out: List[type] = []
    try:
        from _pytest.outcomes import Skipped, XFailed

        out += [Skipped, XFailed]
    except Exception:
        pass
    try:
        import unittest

        out.append(unittest.SkipTest)
    except Exception:
        pass
    return tuple(out) or (KeyboardInterrupt,)


_pytest_running = False


def _patch_pytest(mod: Any) -> None:
    """`_pytest.config` loaded: every Config gets the plugin, as if `-p glint` had been passed.
    `-p no:glint` still turns it off."""
    Config = getattr(mod, "Config", None)
    if Config is None or getattr(Config, "_glint", False):
        return
    Config._glint = True
    init = Config.__init__
    # Registered before pytest's own plugins, and makereport stops at the first answer: ask first.
    try:
        import pluggy

        impl = PytestPlugin.pytest_runtest_makereport
        if not hasattr(impl, "pytest_impl"):
            PytestPlugin.pytest_runtest_makereport = pluggy.HookimplMarker("pytest")(tryfirst=True)(impl)  # type: ignore[method-assign]
    except Exception:
        pass

    def patched_init(self: Any, *a: Any, **k: Any) -> None:
        init(self, *a, **k)
        global _pytest_running
        try:
            pm = self.pluginmanager
            if _on() and not pm.has_plugin("glint") and not pm.is_blocked("glint"):
                pm.register(PytestPlugin(), "glint")
                _pytest_running = True
        except Exception:
            pass

    Config.__init__ = patched_init


# ---------------------------------------------------------------- unittest


def _patch_unittest(mod: Any) -> None:
    """`unittest.result` loaded: failures and errors of any TestResult (python -m unittest, Django's
    test runner), and a summary when the run stops. Under pytest, pytest reports instead."""
    TestResult = getattr(mod, "TestResult", None)
    if TestResult is None or getattr(TestResult, "_glint", False):
        return
    TestResult._glint = True
    add_failure, add_error, start_run, stop_run = TestResult.addFailure, TestResult.addError, TestResult.startTestRun, TestResult.stopTestRun
    add_subtest = getattr(TestResult, "addSubTest", None)

    def report(test: Any, err: Any) -> None:
        if _pytest_running or not err or not _on():
            return
        try:
            exc = err[1]
            name = test.id() if hasattr(test, "id") else str(test)
            where: Dict[str, Any] = {}
            fn = getattr(test, getattr(test, "_testMethodName", ""), None)
            code = getattr(getattr(fn, "__func__", fn), "__code__", None)
            if code is not None:
                where = {"file": code.co_filename, "line": code.co_firstlineno}
            send_failure("unittest", name, exc, "", where)
        except Exception:
            pass

    def patched_failure(self: Any, test: Any, err: Any) -> None:
        report(test, err)
        return add_failure(self, test, err)

    def patched_error(self: Any, test: Any, err: Any) -> None:
        report(test, err)
        return add_error(self, test, err)

    def patched_subtest(self: Any, test: Any, subtest: Any, err: Any) -> None:
        if err is not None:
            report(subtest, err)
        return add_subtest(self, test, subtest, err)  # type: ignore[misc]

    def patched_start(self: Any) -> None:
        try:
            self._glint_start = time.monotonic()
            share_run()
        except Exception:
            pass
        return start_run(self)

    def patched_stop(self: Any) -> None:
        try:
            if not _pytest_running and getattr(self, "_glint_start", None) is not None:
                failed = len(getattr(self, "failures", []))
                errors = len(getattr(self, "errors", []))
                skipped = len(getattr(self, "skipped", []))
                expected_fail = len(getattr(self, "expectedFailures", []))
                run = int(getattr(self, "testsRun", 0))
                counts = {"failed": failed, "errors": errors, "passed": max(0, run - failed - errors - skipped - expected_fail), "skipped": skipped + expected_fail}
                send_summary("unittest", counts, time.monotonic() - self._glint_start)
                self._glint_start = None
        except Exception:
            pass
        return stop_run(self)

    TestResult.addFailure = patched_failure
    TestResult.addError = patched_error
    if add_subtest is not None:
        TestResult.addSubTest = patched_subtest
    TestResult.startTestRun = patched_start
    TestResult.stopTestRun = patched_stop


WATCH = {"_pytest.config": _patch_pytest, "unittest.result": _patch_unittest}


def patch(name: str, module: Any) -> None:
    """Called once a watched module has been imported. Never raises."""
    fn = WATCH.get(name)
    if fn is None or not _on():
        return
    try:
        fn(module)
    except Exception:
        pass

