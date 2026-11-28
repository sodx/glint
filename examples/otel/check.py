"""Runs programs instrumented with OpenTelemetry only against a sandbox glintd and checks what arrives.

    python3 examples/otel/check.py              # every language whose toolchain is here
    python3 examples/otel/check.py go python    # some
    python3 examples/otel/check.py --keep /tmp/otel   # keep (and reuse) builds, venv and jars

None of the programs has Glint code: their OTLP exporters are pointed at glintd's own port with the
standard variables (OTEL_EXPORTER_OTLP_ENDPOINT, OTEL_EXPORTER_OTLP_PROTOCOL, OTEL_SERVICE_NAME), and
glintd's separate 4318 listener is off, so this checks the main port. A language whose toolchain is
missing is skipped with the reason. Downloads (Go modules, a venv, the Java agent jar) go to the work
folder or the toolchain's own cache, never into the program's folder or your shell; glintd runs with
its own HOME, database and port (23900 by default), never your own.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from typing import Any, Callable, Dict, List, Optional, Tuple

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
JAVA_AGENT = "https://repo1.maven.org/maven2/io/opentelemetry/javaagent/opentelemetry-javaagent/2.22.0/opentelemetry-javaagent-2.22.0.jar"

Event = Dict[str, Any]
Result = Tuple[str, List[Tuple[bool, str]], str]


def free_port(preferred: int) -> int:
    for port in (preferred, 0):
        with socket.socket() as s:
            try:
                s.bind(("127.0.0.1", port))
                return s.getsockname()[1]
            except OSError:
                continue
    raise SystemExit("no free port")


def get(url: str, timeout: float = 30) -> Tuple[int, str]:
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers={"x-glint": "1"}), timeout=timeout) as r:
            return r.status, r.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")
    except Exception as e:  # noqa: BLE001
        return 0, str(e)


def wait_http(url: str, seconds: float, proc: Optional[subprocess.Popen] = None) -> bool:
    deadline = time.time() + seconds
    while time.time() < deadline:
        if proc is not None and proc.poll() is not None:
            return False
        if get(url, timeout=2)[0]:
            return True
        time.sleep(0.3)
    return False


def run(cmd: List[str], cwd: str, env: Optional[Dict[str, str]] = None, log: Optional[str] = None, timeout: float = 900) -> bool:
    out = open(log, "a") if log else subprocess.DEVNULL
    try:
        return subprocess.run(cmd, cwd=cwd, env=env, stdout=out, stderr=subprocess.STDOUT, timeout=timeout).returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        return False
    finally:
        if log:
            out.close()


class Checker:
    def __init__(self, work: str, glint: str, port: int) -> None:
        self.work = work
        self.glint = glint
        self.next_port = port + 1
        self.procs: List[subprocess.Popen] = []

    def app_port(self) -> int:
        port = free_port(self.next_port)
        self.next_port = port + 1
        return port

    def env(self, service: str, **extra: str) -> Dict[str, str]:
        """A clean environment: OTel settings only, nothing of Glint's SDKs or shims."""
        env = {k: v for k, v in os.environ.items() if not k.startswith(("GLINT_", "OTEL_")) and k not in ("NODE_OPTIONS", "PYTHONPATH", "JAVA_TOOL_OPTIONS")}
        env.update(
            OTEL_EXPORTER_OTLP_ENDPOINT=self.glint,
            OTEL_EXPORTER_OTLP_PROTOCOL="http/protobuf",
            OTEL_SERVICE_NAME=service,
            OTEL_METRICS_EXPORTER="none",
            PYTHONNOUSERSITE="1",
        )
        env.update(extra)
        return env

    def start(self, cmd: List[str], cwd: str, env: Dict[str, str], log: str) -> subprocess.Popen:
        p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=open(log, "a"), stderr=subprocess.STDOUT, start_new_session=True)
        self.procs.append(p)
        return p

    def stop(self, p: subprocess.Popen) -> None:
        try:
            os.killpg(p.pid, 15)
            p.wait(10)
        except Exception:  # noqa: BLE001
            try:
                os.killpg(p.pid, 9)
            except Exception:  # noqa: BLE001
                pass

    def stop_all(self) -> None:
        for p in self.procs:
            if p.poll() is None:
                self.stop(p)

    def events(self, project: str) -> List[Event]:
        status, body = get(f"{self.glint}/v1/events?limit=2000")
        if status != 200:
            return []
        return [e for e in json.loads(body)["events"] if e.get("project") == project]

    def runs(self, project: str) -> List[Event]:
        status, body = get(f"{self.glint}/v1/runs?limit=200")
        return [r for r in json.loads(body).get("runs", []) if r.get("project") == project] if status == 200 else []

    def wait(self, project: str, ok: Callable[[List[Event]], bool], seconds: float = 20) -> List[Event]:
        deadline = time.time() + seconds
        evs: List[Event] = []
        while time.time() < deadline:
            evs = self.events(project)
            if ok(evs):
                break
            time.sleep(0.5)
        return evs


# ---------------------------------------------------------------- what every language must show


def by_kind(evs: List[Event], kind: str) -> List[Event]:
    return [e for e in evs if e["kind"] == kind]


def root(evs: List[Event], name: str) -> Optional[Event]:
    return next((e for e in by_kind(evs, "core.measure") if not e.get("parent") and e["payload"].get("name") == name), None)


def level(e: Optional[Event]) -> Optional[str]:
    return (e or {}).get("meta", {}).get("level")


def same_run(a: Optional[Event], b: Optional[Event]) -> bool:
    return bool(a and b and a["run"] == b["run"])


def common(c: Checker, project: str, evs: List[Event], ok_route: str, boom_route: str, label: str, sql_text: str, app_file: str, boom_class: str) -> List[Tuple[bool, str]]:
    checks: List[Tuple[bool, str]] = []
    ok = root(evs, f"GET {ok_route} → 200")
    checks.append((ok is not None and ok["meta"].get("label") == label and ok["payload"].get("route") == ok_route.split(" ")[0],
                   f"a request is a run named `GET {ok_route} → 200`, labelled {label}, with its route"))
    sql = next((e for e in by_kind(evs, "sql.query") if sql_text in e["payload"].get("sql", "")), None)
    checks.append((same_run(sql, ok) and bool(sql and sql.get("parent")) and isinstance((sql or {}).get("payload", {}).get("duration_ms"), (int, float)),
                   "its database span is a sql.query with statement and duration, in the request's call tree"))
    boom = root(evs, f"GET {boom_route} → 500")
    checks.append((level(boom) == "error", f"a 500 is a failed run `GET {boom_route} → 500`"))
    x = next((e for e in by_kind(evs, "core.exception") if same_run(e, boom)), None)
    frames = (x or {}).get("payload", {}).get("frames", [])
    checks.append((bool(x) and boom_class in x["payload"].get("class", "") and str((x or {}).get("origin", {}).get("file", "")).endswith(app_file) and any(f.get("vendor") for f in frames),
                   f"its exception is a core.exception ({boom_class}) located in {app_file}, library frames marked"))
    runs = c.runs(project)
    checks.append((any(r.get("name") == f"GET {boom_route} → 500" and r.get("kind") == "request" and r.get("errors", 0) >= 1 for r in runs),
                   "Runs lists it as a failed request"))
    return checks


def handled(evs: List[Event], text: str) -> Tuple[bool, str]:
    e = next((e for e in evs if text in json.dumps(e["payload"]) and e["kind"] in ("core.log", "core.exception") and level(e) == "error"), None)
    return (bool(e) and e["meta"].get("handled") is True, f"an error the program logged and went on from is a handled error ({text!r})")


# ---------------------------------------------------------------- languages


def go(c: Checker) -> Result:
    if not shutil.which("go"):
        return "skip", [], "go is not installed"
    src = os.path.join(HERE, "go")
    binary = os.path.join(c.work, "otel-go")
    log = os.path.join(c.work, "go.log")
    if not run(["go", "build", "-o", binary, "."], src, dict(os.environ, GOFLAGS="-mod=mod"), log):
        return "fail", [(False, f"go build failed (see {log})")], ""
    port = c.app_port()
    project = "otel-go"
    # gzip on both exporters: the Go SDK's own option, and what several SDKs send by default.
    p = c.start([binary], c.work, c.env(project, PORT=str(port), OTEL_EXPORTER_OTLP_COMPRESSION="gzip"), log)
    base = f"http://127.0.0.1:{port}"
    if not wait_http(base + "/down", 30, p):
        return "fail", [(False, f"the app did not start (see {log})")], ""
    for path in ("/orders/7", "/boom", "/upstream", "/logged"):
        get(base + path)
    evs = c.wait(project, lambda evs: root(evs, "GET /boom → 500") is not None and any("exchange rates" in json.dumps(e["payload"]) for e in evs) and any(e["kind"] == "http.request" for e in evs))
    checks = common(c, project, evs, "/orders/{id}", "/boom", "Go (OpenTelemetry)", "SELECT id, total FROM orders", "main.go", "errorString")
    call = next(iter(by_kind(evs, "http.request")), None)
    checks.append((bool(call) and call["payload"].get("status") == 503 and level(call) == "error" and same_run(call, root(evs, "GET /upstream → 502")),
                   "an outgoing call that answered 503 is an http.request error in the request's run"))
    checks.append(handled(evs, "could not refresh exchange rates"))
    info = next((e for e in by_kind(evs, "core.log") if e["payload"].get("message") == "order loaded"), None)
    checks.append((same_run(info, root(evs, "GET /orders/{id} → 200")), "an INFO log inside a request is kept in that request's run"))
    c.stop(p)
    return ("pass" if all(ok for ok, _ in checks) else "fail"), checks, "otelhttp, slog bridge, protobuf + gzip"


def python(c: Checker) -> Result:
    py = shutil.which("python3.13") or shutil.which("python3.12") or "/opt/homebrew/bin/python3"
    if not os.path.exists(py):
        py = shutil.which("python3") or ""
    if not py:
        return "skip", [], "python3 is not installed"
    venv = os.path.join(c.work, "otel-venv")
    log = os.path.join(c.work, "python.log")
    pip = os.path.join(venv, "bin", "pip")
    if not os.path.exists(pip) and not run([py, "-m", "venv", venv], c.work, log=log):
        return "fail", [(False, f"could not make a venv (see {log})")], ""
    packages = ["flask", "opentelemetry-distro", "opentelemetry-exporter-otlp-proto-http", "opentelemetry-instrumentation-flask", "opentelemetry-instrumentation-sqlite3"]
    if not run([pip, "install", "-q", *packages], c.work, log=log):
        return "skip", [], f"could not install the OpenTelemetry agent (offline? see {log})"
    port = c.app_port()
    project = "otel-python"
    env = c.env(project, PORT=str(port), OTEL_TRACES_EXPORTER="otlp", OTEL_LOGS_EXPORTER="otlp",
                OTEL_PYTHON_LOGGING_AUTO_INSTRUMENTATION_ENABLED="true", OTEL_BSP_SCHEDULE_DELAY="200", OTEL_BLRP_SCHEDULE_DELAY="200")
    p = c.start([os.path.join(venv, "bin", "opentelemetry-instrument"), os.path.join(venv, "bin", "python"), os.path.join(HERE, "python", "app.py")], os.path.join(HERE, "python"), env, log)
    base = f"http://127.0.0.1:{port}"
    if not wait_http(base + "/orders/1", 30, p):
        return "fail", [(False, f"the app did not start (see {log})")], ""
    for path in ("/orders/1", "/boom", "/logged"):
        get(base + path)
    route = "/orders/<int:order_id>"
    # Logged exceptions inside a request are held a few seconds by glintd (see the next check).
    evs = c.wait(project, lambda evs: root(evs, "GET /boom → 500") is not None and any(e["kind"] == "core.exception" and e["meta"].get("handled") for e in evs), seconds=30)
    checks = common(c, project, evs, route, "/boom", "Python (OpenTelemetry)", "SELECT total FROM orders", "app.py", "ZeroDivisionError")
    boom = root(evs, "GET /boom → 500")
    told = [e for e in by_kind(evs, "core.exception") if same_run(e, boom)]
    checks.append((len(told) == 1 and not told[0]["meta"].get("handled"),
                   "the 500's exception, which Flask also logs, is told once, as a crash"))
    logged = next((e for e in by_kind(evs, "core.exception") if e["meta"].get("label") == "logged" and e["payload"].get("class") == "KeyError"), None)
    checks.append((bool(logged) and logged["meta"].get("handled") is True and logged["payload"].get("class") == "KeyError" and str(logged["origin"].get("file", "")).endswith("app.py"),
                   "logging.exception() is a handled core.exception (KeyError) located in app.py"))
    c.stop(p)
    return ("pass" if all(ok for ok, _ in checks) else "fail"), checks, "opentelemetry-instrument, Flask, sqlite3, logging"


def java(c: Checker) -> Result:
    if not shutil.which("java") or subprocess.run(["java", "-version"], capture_output=True).returncode != 0:
        return "skip", [], "no Java runtime"
    log = os.path.join(c.work, "java.log")
    agent = os.path.join(c.work, os.path.basename(JAVA_AGENT))
    if not os.path.exists(agent):
        try:
            urllib.request.urlretrieve(JAVA_AGENT, agent)
        except Exception as e:  # noqa: BLE001
            return "skip", [], f"could not fetch the OpenTelemetry Java agent: {e}"
    classes = os.path.join(c.work, "java-classes")
    if not run(["javac", "-d", classes, os.path.join(HERE, "java", "Orders.java")], c.work, log=log):
        return "fail", [(False, f"javac failed (see {log})")], ""
    port = c.app_port()
    project = "otel-java"
    env = c.env(project, PORT=str(port), OTEL_BSP_SCHEDULE_DELAY="200", OTEL_BLRP_SCHEDULE_DELAY="200", OTEL_LOGS_EXPORTER="otlp")
    p = c.start(["java", f"-javaagent:{agent}", "-cp", classes, "Orders"], c.work, env, log)
    base = f"http://127.0.0.1:{port}"
    if not wait_http(base + "/orders/1", 60, p):
        return "fail", [(False, f"the app did not start (see {log})")], ""
    for path in ("/orders/1", "/boom", "/logged"):
        get(base + path)
    evs = c.wait(project, lambda evs: any(e["kind"] == "core.exception" for e in evs) and any(level(e) == "error" and e["meta"].get("handled") for e in evs), seconds=30)
    names = sorted({str(e["payload"].get("name")) for e in by_kind(evs, "core.measure") if not e.get("parent")})
    x = next(iter(by_kind(evs, "core.exception")), None)
    checks = [
        (any(n.startswith("GET ") and n.endswith("→ 500") for n in names), f"a 500 is a failed request run (runs: {', '.join(names) or 'none'})"),
        (bool(x) and "IllegalStateException" in x["payload"].get("class", "") and str(x["origin"].get("file", "")).endswith("Orders.java"),
         "its exception is a core.exception located in Orders.java"),
        handled(evs, "could not refresh exchange rates"),
    ]
    c.stop(p)
    return ("pass" if all(ok for ok, _ in checks) else "fail"), checks, "OpenTelemetry Java agent, com.sun.net.httpserver, java.util.logging"


LANGUAGES: Dict[str, Callable[[Checker], Result]] = {"go": go, "python": python, "java": java}


def glintd_binary(arg: Optional[str]) -> Optional[str]:
    target = os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target")
    for path in (arg, os.environ.get("GLINTD"), os.path.join(target, "release/glintd"), os.path.join(target, "debug/glintd")):
        if path and os.path.isfile(path) and os.access(path, os.X_OK):
            return path
    return None


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("languages", nargs="*", help=f"some of: {', '.join(LANGUAGES)} (default: all)")
    ap.add_argument("--keep", metavar="DIR", help="work folder to keep and reuse")
    ap.add_argument("--glintd", metavar="PATH", help="glintd binary (default: target/release/glintd, then $GLINTD)")
    ap.add_argument("--port", type=int, default=23900, help="port for the sandbox glintd (default: 23900, or a free one); apps take the next ones")
    args = ap.parse_args()
    names = args.languages or list(LANGUAGES)
    unknown = [n for n in names if n not in LANGUAGES]
    if unknown:
        ap.error(f"unknown language {', '.join(unknown)}; choose from {', '.join(LANGUAGES)}")
    binary = glintd_binary(args.glintd)
    if binary is None:
        print("no glintd binary: run `cargo build --release -p glintd` or pass --glintd", file=sys.stderr)
        return 2
    work = os.path.abspath(args.keep) if args.keep else tempfile.mkdtemp(prefix="glint-otel-")
    os.makedirs(work, exist_ok=True)
    port = free_port(args.port)
    glint = f"http://127.0.0.1:{port}"
    home = os.path.join(work, "home")
    shutil.rmtree(home, ignore_errors=True)
    os.makedirs(home)
    daemon_env = dict(os.environ, HOME=home, GLINT_DB=os.path.join(home, "glint.db"), GLINT_ADDR=f"127.0.0.1:{port}", GLINT_OTLP_ADDR="off")
    c = Checker(work, glint, port)
    daemon = c.start([binary], work, daemon_env, os.path.join(work, "glintd.log"))
    failed = False
    try:
        if not wait_http(glint + "/v1/info", 15, daemon):
            print(f"glintd did not start (see {work}/glintd.log)", file=sys.stderr)
            return 2
        print(f"sandbox glintd {glint}, work folder {work}\n")
        for name in names:
            try:
                status, checks, note = LANGUAGES[name](c)
            except Exception as e:  # noqa: BLE001
                status, checks, note = "fail", [(False, f"the check crashed: {e!r}")], ""
            print(f"{name}: {status.upper()}" + (f" ({note})" if note else ""))
            for ok, desc in checks:
                print(f"  {'ok  ' if ok else 'FAIL'} {desc}")
            failed = failed or status == "fail"
    finally:
        c.stop_all()
        if not args.keep:
            shutil.rmtree(work, ignore_errors=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
