"""Runs each framework example against a sandbox glintd and checks what arrives.

    python3 examples/frameworks/check.py                 # all of them
    python3 examples/frameworks/check.py django express  # some
    python3 examples/frameworks/check.py --keep /tmp/fw  # keep (and reuse) the apps and installs

A framework whose toolchain is missing (php and composer, python3, node and npm) is skipped with
the reason. Dependencies are installed into a temporary folder (a venv, node_modules, a fresh
Laravel app), never globally; the folder is deleted at the end unless --keep is given. Nothing
touches your own glintd, ~/.glint or shell profile: the SDKs are loaded from this checkout the way
`glint install` would load them, and glintd runs with its own HOME, database and port.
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
SDKS = os.path.join(ROOT, "sdks")


# ---------------------------------------------------------------- plumbing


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
        # glintd wants X-Glint on reads; the apps under test ignore it.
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
        status, _ = get(url, timeout=2)
        if status:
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
    def __init__(self, work: str, glint: str) -> None:
        self.work = work
        self.glint = glint
        self.procs: List[subprocess.Popen] = []
        self.inst = self._layout()

    def _layout(self) -> Dict[str, str]:
        """The SDKs laid out the way `glint install` writes them to ~/.glint/sdk, from this checkout."""
        inst = os.path.join(self.work, "sdk")
        for d in ("php", "js", "python-shim"):
            os.makedirs(os.path.join(inst, d), exist_ok=True)
        for link, target in (("php/src", "php/src"), ("js/src", "js/src")):
            path = os.path.join(inst, link)
            if not os.path.islink(path):
                os.symlink(os.path.join(SDKS, target), path)
        shutil.copy(os.path.join(SDKS, "global/autoload.php"), os.path.join(inst, "php/autoload.php"))
        shutil.copy(os.path.join(SDKS, "global/global.mjs"), os.path.join(inst, "js/global.mjs"))
        with open(os.path.join(SDKS, "global/glint_builtin.py")) as f:
            shim = f.read().replace("__GLINT_SDK__", os.path.join(SDKS, "python"))
        with open(os.path.join(inst, "python-shim/glint_builtin.py"), "w") as f:
            f.write(shim)
        ini = os.path.join(inst, "php-ini")
        os.makedirs(ini, exist_ok=True)
        with open(os.path.join(ini, "zz-glint-check.ini"), "w") as f:
            f.write(f'auto_prepend_file="{os.path.join(inst, "php/autoload.php")}"\n')
        return {"root": inst, "php_ini": ini, "node": os.path.join(inst, "js/global.mjs"), "shim": os.path.join(inst, "python-shim")}

    def env(self, project: str, **extra: str) -> Dict[str, str]:
        env = dict(os.environ)
        env.update(GLINT_URL=self.glint, GLINT_PROJECT=project, GLINT_ENABLED="1", PYTHONNOUSERSITE="1", NEXT_TELEMETRY_DISABLED="1")
        env["NODE_OPTIONS"] = f"--import=file://{self.inst['node']}"
        # Appends to PHP's own scan directory, so this prepend wins over an installed one.
        env["PHP_INI_SCAN_DIR"] = os.pathsep + self.inst["php_ini"]
        env.pop("APP_ENV", None)
        env.update(extra)
        return env

    def start(self, cmd: List[str], cwd: str, env: Dict[str, str], log: str) -> subprocess.Popen:
        p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=open(log, "a"), stderr=subprocess.STDOUT, start_new_session=True)
        self.procs.append(p)
        return p

    def stop(self, p: subprocess.Popen) -> None:
        try:
            os.killpg(p.pid, 15)
            p.wait(5)
        except Exception:
            try:
                os.killpg(p.pid, 9)
            except Exception:
                pass

    def stop_all(self) -> None:
        for p in self.procs:
            if p.poll() is None:
                self.stop(p)

    def events(self, project: str) -> List[Dict[str, Any]]:
        status, body = get(f"{self.glint}/v1/events?limit=1000")
        if status != 200:
            return []
        return [e for e in json.loads(body)["events"] if e.get("project") == project]

    def wait(self, project: str, ok: Callable[[List[Dict[str, Any]]], bool], seconds: float = 15) -> List[Dict[str, Any]]:
        deadline = time.time() + seconds
        evs: List[Dict[str, Any]] = []
        while time.time() < deadline:
            evs = self.events(project)
            if ok(evs):
                break
            time.sleep(0.4)
        return evs


# ---------------------------------------------------------------- what every integration must show


def roots(evs: List[Dict[str, Any]], label: str) -> List[Dict[str, Any]]:
    # a request's phases carry the framework's label too, but have the root as their parent
    return [e for e in evs if e["kind"] == "core.measure" and (e.get("meta") or {}).get("label") == label and not e.get("parent")]


def phases_of(evs: List[Dict[str, Any]], root: Dict[str, Any]) -> List[Dict[str, Any]]:
    """The request's phases (docs/design/request-trace.md): measures right under its root."""
    return [e for e in evs if e["kind"] == "core.measure" and e.get("parent") == root["id"] and e["run"] == root["run"]]


def under(evs: List[Dict[str, Any]], root: Dict[str, Any]) -> List[Dict[str, Any]]:
    """Events nested under root at any depth (a request's phases sit between it and its events)."""
    by_id = {e["id"]: e for e in evs}
    out = []
    for e in evs:
        seen, p = 0, e.get("parent")
        while p and seen < 20:
            if p == root["id"]:
                out.append(e)
                break
            p, seen = (by_id.get(p) or {}).get("parent"), seen + 1
    return out


def common(evs: List[Dict[str, Any]], label: str, app_file: str, orders: str, boom: str, sql: bool = True) -> List[Tuple[bool, str]]:
    """Request runs, SQL nested under them with the app line, the exception, the failed call."""
    out: List[Tuple[bool, str]] = []
    rs = roots(evs, label)
    order_root = next((r for r in rs if orders in (r["payload"].get("route") or r["payload"].get("url") or "") and r["payload"].get("status") == 200), None)
    out.append((order_root is not None, f"request summary for {orders} with status 200 ({label})"))
    if order_root is not None:
        kids = [e for e in under(evs, order_root) if e["run"] == order_root["run"]]
        q = [e for e in kids if e["kind"] == "sql.query"]
        out.append((not sql or (len(q) >= 2 and order_root["payload"].get("queries", 0) >= 2), f"{len(q)} queries nest under it, summary counts {order_root['payload'].get('queries')}"))
        if sql:
            at = (q[0].get("origin") or {}).get("file", "") if q else ""
            out.append((at.endswith(app_file), f"SQL points at the app line ({os.path.basename(at) or 'none'}:{(q[0].get('origin') or {}).get('line') if q else ''})"))
        other = {e["run"] for e in rs if e is not order_root}
        out.append((order_root["run"] not in other, "each request is a run of its own"))
    boom_root = next((r for r in rs if boom in (r["payload"].get("url") or "")), None)
    out.append((boom_root is not None and boom_root["payload"].get("status") == 500 and (boom_root.get("meta") or {}).get("level") == "error", f"{boom} summary has status 500 as an error"))
    exc = [e for e in evs if e["kind"] == "core.exception" and boom in json.dumps((e["payload"].get("context") or {}))]
    out.append((len(exc) == 1, f"the exception arrives once with its request ({len(exc)} found)"))
    if exc and boom_root is not None:
        out.append((exc[0] in under(evs, boom_root), "the exception nests under its request"))
        out.append(((exc[0].get("origin") or {}).get("file", "").endswith(app_file), f"the exception points at the app ({os.path.basename((exc[0].get('origin') or {}).get('file', ''))}:{(exc[0].get('origin') or {}).get('line')})"))
    http = [e for e in evs if e["kind"] == "http.request" and "127.0.0.1:59999" in e["payload"].get("url", "")]
    # Nothing listens on that port of this machine: since refused local calls stopped counting as
    # failures (a check polling a server still starting), it arrives as a warning marked refused.
    h = http[0] if http else {}
    out.append((bool(http) and (h.get("meta") or {}).get("level") == "warn" and h["payload"].get("refused") is True, f"the failed outgoing call arrives, as a warning since this machine refused it ({(h.get('meta') or {}).get('level')}, refused={h.get('payload', {}).get('refused')})"))
    return out


# ---------------------------------------------------------------- frameworks

Result = Tuple[str, List[Tuple[bool, str]], str]  # status, checks, note


def python_env(c: Checker, packages: List[str]) -> Optional[str]:
    if not shutil.which("python3"):
        return None
    venv = os.path.join(c.work, "venv")
    py = os.path.join(venv, "bin", "python")
    log = os.path.join(c.work, "pip.log")
    if not os.path.exists(py) and not run([sys.executable, "-m", "venv", venv], c.work, log=log):
        return None
    if not run([py, "-m", "pip", "install", "-q", *packages], c.work, log=log):
        return None
    site = subprocess.run([py, "-c", "import sysconfig; print(sysconfig.get_paths()['purelib'])"], capture_output=True, text=True).stdout.strip()
    with open(os.path.join(site, "glint.pth"), "w") as f:
        f.write(f"{c.inst['shim']}\nimport glint_builtin\n")
    return py


def check_python(c: Checker, name: str, label: str, packages: List[str], cmd: Callable[[str, int], List[str]]) -> Result:
    py = python_env(c, packages)
    if py is None:
        return "skip", [], f"python3 missing or `pip install {' '.join(packages)}` failed (see pip.log)"
    port = free_port({"django": 8781, "flask": 8782, "fastapi": 8783}[name])
    app = os.path.join(HERE, name, "app.py")
    project = f"check-{name}"
    p = c.start(cmd(py, port), os.path.join(HERE, name), c.env(project), os.path.join(c.work, f"{name}.log"))
    base = f"http://127.0.0.1:{port}"
    if not wait_http(base + "/orders/ada", 120, p):
        return "fail", [(False, f"{name} did not start (see {name}.log)")], ""
    for path in ("/orders/ada", "/orders/ada", "/boom", "/upstream"):
        get(base + path)
    evs = c.wait(project, lambda e: len(roots(e, label)) >= 4 and any(x["kind"] == "http.request" for x in e), 30)
    c.stop(p)
    checks = common(evs, label, app, "/orders/", "/boom")
    logs = [e for e in evs if e["kind"] == "core.log" and "has" in e["payload"].get("message", "")]
    checks.append((bool(logs) and (logs[0].get("origin") or {}).get("file") == app, "logging records arrive with their line"))
    # The request trace: phases under the root, the queries under a phase with their component,
    # and the per-component summary on the root.
    order_root = next((r for r in roots(evs, label) if "/orders/" in (r["payload"].get("url") or "") and r["payload"].get("status") == 200), None)
    if order_root is not None:
        names = [e["payload"]["name"] for e in phases_of(evs, order_root)]
        checks.append((len(names) >= 3, f"the request is a call tree of its phases ({', '.join(names)})"))
        q = [e for e in under(evs, order_root) if e["kind"] == "sql.query"]
        comps = sorted({e["payload"].get("component") or "-" for e in q})
        checks.append((bool(q) and all(e.get("parent") != order_root["id"] for e in q) and "app app" in comps, f"its queries nest under a phase and name their component ({', '.join(comps)})"))
        summary = order_root["payload"].get("components") or []
        checks.append((any(r.get("name") == "app app" and r.get("queries", 0) >= 1 for r in summary), f"the root sums up per component ({', '.join(r.get('name', '?') + ' ' + str(r.get('queries')) for r in summary)})"))
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


def django(c: Checker) -> Result:
    return check_python(c, "django", "Django", ["django", "requests"], lambda py, port: [py, "app.py", "runserver", str(port), "--noreload"])


def flask(c: Checker) -> Result:
    return check_python(c, "flask", "Flask", ["flask", "sqlalchemy", "requests"], lambda py, port: [py, "app.py", str(port)])


def fastapi(c: Checker) -> Result:
    return check_python(c, "fastapi", "FastAPI", ["fastapi", "uvicorn", "sqlalchemy", "httpx"], lambda py, port: [py, "app.py", str(port)])


def npm_app(c: Checker, name: str, extra: List[str] = ()) -> Optional[str]:
    if not (shutil.which("node") and shutil.which("npm")):
        return None
    dest = os.path.join(c.work, name)
    if not os.path.isdir(dest):
        shutil.copytree(os.path.join(HERE, name), dest)
    if not os.path.isdir(os.path.join(dest, "node_modules")) or extra:
        if not run(["npm", "install", "--no-audit", "--no-fund", "--loglevel=error", *extra], dest, env=dict(os.environ, NODE_OPTIONS=""), log=os.path.join(c.work, "npm.log")):
            return None
    return dest


def postgres(c: Checker) -> Optional[str]:
    """A throwaway PostgreSQL cluster in the work folder, if PostgreSQL is installed."""
    server = shutil.which("postgres")
    bindir = os.path.dirname(os.path.realpath(server)) if server else ""
    initdb = shutil.which("initdb") or os.path.join(bindir, "initdb")
    pg_ctl = shutil.which("pg_ctl") or os.path.join(bindir, "pg_ctl")
    if not (os.access(initdb, os.X_OK) and os.access(pg_ctl, os.X_OK)):
        return None
    c.pg_ctl = pg_ctl  # type: ignore[attr-defined]
    data = os.path.join(c.work, "pg")
    log = os.path.join(c.work, "postgres.log")
    if not os.path.isdir(data) and not run([initdb, "-D", data, "-A", "trust", "-U", "postgres", "--locale=C", "-E", "UTF8"], c.work, env=dict(os.environ, LC_ALL="C", LANG="C"), log=log):
        return None
    port = free_port(5491)
    if not run([pg_ctl, "-D", data, "-l", log, "-w", "-o", f"-p {port} -c listen_addresses=127.0.0.1 -c unix_socket_directories=''", "start"], c.work, env=dict(os.environ, LC_ALL="C", LANG="C"), log=log, timeout=60):
        return None
    c.pg_data = data  # type: ignore[attr-defined]
    return f"postgres://postgres@127.0.0.1:{port}/postgres"


def express(c: Checker) -> Result:
    dest = npm_app(c, "express")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` failed (see npm.log)"
    pg = postgres(c)
    port = free_port(8785)
    project = "check-express"
    p = c.start(["node", "app.mjs", str(port)], dest, c.env(project, **({"PG_URL": pg} if pg else {})), os.path.join(c.work, "express.log"))
    base = f"http://127.0.0.1:{port}"
    if not wait_http(base + "/orders/ada", 60, p):
        return "fail", [(False, "express did not start (see express.log)")], ""
    paths = ["/orders/ada", "/orders/ada", "/boom", "/upstream"] + (["/pg/ada"] if pg else [])
    for path in paths:
        get(base + path)
    evs = c.wait(project, lambda e: len(roots(e, "Express")) >= len(paths) + 1)  # + the start probe
    c.stop(p)
    if pg:
        run([c.pg_ctl, "-D", c.pg_data, "-m", "fast", "stop"], c.work, log=os.path.join(c.work, "postgres.log"))  # type: ignore[attr-defined]
    checks = common(evs, "Express", os.path.join(dest, "app.mjs"), "/orders/", "/boom")
    up = next((r for r in roots(evs, "Express") if "/upstream" in r["payload"].get("url", "")), None)
    checks.append((up is not None and any(e["kind"] == "core.exception" for e in under(evs, up)), "an error passed to next() is reported too"))
    # The request trace (docs/design/request-trace.md): phases, the route's queries under its phase, components.
    orders = next((r for r in roots(evs, "Express") if "/orders/" in r["payload"].get("url", "")), None)
    phases = sorted((e for e in evs if orders and e.get("parent") == orders["id"] and e["kind"] == "core.measure"), key=lambda e: e["ts"])
    route = next((e for e in phases if e["payload"]["name"] == "route GET /orders/:customer"), None)
    route_sql = [e for e in evs if route and e.get("parent") == route["id"] and e["kind"] == "sql.query"]
    names = [e["payload"]["name"] for e in phases]
    checks.append((route is not None and bool(names) and names[-1] == "response" and len(route_sql) == 2 and all(e["payload"].get("component") == "app" for e in route_sql), f"the request is a call tree of phases, the route's queries under its phase with component app ({', '.join(names)})"))
    comps = (orders or {}).get("payload", {}).get("components") or []
    checks.append((any(c.get("name") == "app" and c.get("queries") == 2 for c in comps), f"the root counts queries per component ({comps})"))
    if pg:
        q = [e for e in evs if e["kind"] == "sql.query" and e["payload"].get("conn") == "pg"]
        at = (q[0].get("origin") or {}) if q else {}
        checks.append((bool(q) and q[0]["payload"].get("rows") == 1 and at.get("file", "").endswith("app.mjs"), f"pg queries arrive with rows and the app line ({len(q)} found, {os.path.basename(at.get('file', '')) or 'no file'}:{at.get('line')})"))
    note = "" if pg else "pg not checked: PostgreSQL (initdb, pg_ctl) not found"
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, note


def prisma(c: Checker) -> Result:
    """Prisma and better-sqlite3 in one script: each statement with its bindings, the failing ones, the app line."""
    dest = npm_app(c, "prisma")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` failed (see npm.log)"
    project = "check-prisma"
    env = c.env(project, DATABASE_URL="file:" + os.path.join(c.work, "prisma.db"))
    prisma_bin = os.path.join(dest, "node_modules", ".bin", "prisma")
    for args in (["generate"], ["db", "push", "--skip-generate"]):
        if not run([prisma_bin, *args], dest, env=env, log=os.path.join(c.work, "prisma.log")):
            return "fail", [(False, f"prisma {args[0]} failed (see prisma.log)")], ""
    ok = run(["node", "app.mjs"], dest, env=env, log=os.path.join(c.work, "prisma-app.log"))
    evs = c.wait(project, lambda e: sum(1 for x in e if x["kind"] == "sql.query") >= 10, 20)
    q = [e for e in evs if e["kind"] == "sql.query"]
    lite = [e for e in q if e["payload"].get("conn") == "sqlite"]
    pr = [e for e in q if e["payload"].get("conn") == "prisma"]
    line = lambda e: os.path.basename((e.get("origin") or {}).get("file", ""))
    failed_pr = next((e for e in pr if "P2002" in (e["payload"].get("error") or "")), None)
    finds = [e for e in pr if e["payload"]["sql"].startswith("SELECT") and "ada@example.com" in json.dumps(e["payload"].get("bindings"))]
    checks = [
        (ok, "the script runs to the end (see prisma-app.log)"),
        (len(lite) >= 4 and all(line(e) == "app.mjs" for e in lite), f"better-sqlite3 statements arrive with the app line ({len(lite)} found)"),
        (any((e.get("meta") or {}).get("level") == "error" for e in lite), "the failing better-sqlite3 insert arrives as an error"),
        (len(pr) >= 6 and all(line(e) == "app.mjs" or e["payload"]["sql"] in ("BEGIN IMMEDIATE", "COMMIT") for e in pr), f"Prisma statements arrive with the app line ({len(pr)} found)"),
        (failed_pr is not None and failed_pr["payload"]["sql"].startswith("INSERT") and (failed_pr.get("meta") or {}).get("level") == "error", "the failing Prisma insert arrives with its SQL and P2002"),
        (len(finds) == 1, f"a Prisma findMany is recorded once, not twice ({len(finds)} found)"),
        (not any(e["kind"] == "core.exception" for e in evs), "nothing is reported as an exception"),
    ]
    return "pass" if all(good for good, _ in checks) else "fail", checks, ""


def nextjs(c: Checker) -> Result:
    dest = npm_app(c, "nextjs")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` failed (see npm.log)"
    port = free_port(8786)
    project = "check-nextjs"
    p = c.start([os.path.join(dest, "node_modules/.bin/next"), "dev", "-p", str(port)], dest, c.env(project), os.path.join(c.work, "nextjs.log"))
    base = f"http://127.0.0.1:{port}"
    if not wait_http(base + "/api/orders", 120, p):
        return "fail", [(False, "next dev did not start (see nextjs.log)")], ""
    for path in ("/api/orders?customer=ada", "/api/orders?customer=ada", "/api/boom", "/api/boom"):
        get(base + path, timeout=120)
    evs = c.wait(project, lambda e: len(roots(e, "Next.js")) >= 4, 30)
    c.stop(p)
    checks = common(evs, "Next.js", "route.js", "/api/orders", "/api/boom")
    # Next.js compiles route files; the SQL line points into .next/ unless source maps apply.
    checks = [(ok or "points at the app" in d, d + ("" if ok else " (compiled code, not counted)")) for ok, d in checks if "failed outgoing" not in d]
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, "failed fetch() is covered by the express check"


def vite(c: Checker) -> Result:
    dest = npm_app(c, "vite")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` failed (see npm.log)"
    cfg = os.path.join(dest, "vite.config.js")
    with open(cfg) as f:
        text = f.read().replace("../../../sdks/js/src/vite.js", os.path.join(SDKS, "js/src/vite.js"))
    with open(cfg, "w") as f:
        f.write(text)
    port = free_port(8787)
    env = c.env("check-vite", GLINT_PROJECT="")
    env.pop("GLINT_PROJECT")
    vite_bin = os.path.join(dest, "node_modules/.bin/vite")
    p = c.start([vite_bin, "--host", "127.0.0.1", "--port", str(port), "--strictPort"], dest, env, os.path.join(c.work, "vite.log"))
    ok = wait_http(f"http://127.0.0.1:{port}/", 30, p)
    _, html = get(f"http://127.0.0.1:{port}/")
    c.stop(p)
    tag = f'src="{c.glint}/v1/browser.js"'
    checks = [(ok and tag in html and 'data-project="vite"' in html, "the dev page gets the browser script with the project name")]
    built = run([vite_bin, "build"], dest, env=env, log=os.path.join(c.work, "vite.log"))
    out = ""
    try:
        with open(os.path.join(dest, "dist/index.html")) as f:
            out = f.read()
    except OSError:
        pass
    checks.append((built and out != "" and "browser.js" not in out, "a production build has no browser script"))
    return "pass" if all(x for x, _ in checks) else "fail", checks, ""


def react_native(c: Checker) -> Result:
    """Metro with withGlint(): the device module in development bundles only, bundling errors
    from Metro, and the device module itself (run in Node with React Native faked) against glintd.
    No simulator is started; docs/capture.md has the steps for one."""
    if not (shutil.which("node") and shutil.which("npm")):
        return "skip", [], "node or npm missing"
    dest = os.path.join(c.work, "react-native")
    log = os.path.join(c.work, "react-native.log")
    if not os.path.isdir(dest):
        shutil.copytree(os.path.join(HERE, "react-native"), dest)
        pkg = os.path.join(dest, "package.json")
        with open(pkg) as f:
            text = f.read().replace("file:../../../sdks/js", "file:" + os.path.join(SDKS, "js"))
        with open(pkg, "w") as f:
            f.write(text)
    if not os.path.isdir(os.path.join(dest, "node_modules")):
        if not run(["npm", "install", "--no-audit", "--no-fund", "--loglevel=error"], dest, env=dict(os.environ, NODE_OPTIONS=""), log=log):
            return "skip", [], "`npm install` failed (see react-native.log)"
    # Files the app never imports, bundled on their own to make Metro fail.
    with open(os.path.join(dest, "broken.js"), "w") as f:
        f.write("export default function Broken() {\n  return <View>{items.map((i) => i.name}</View>;\n}\n")
    with open(os.path.join(dest, "unresolved.js"), "w") as f:
        f.write('import Nope from "./does-not-exist";\nexport default Nope;\n')
    # The other way in, for apps that cannot change metro.config.js.
    with open(os.path.join(dest, "manual.js"), "w") as f:
        f.write('import "glint-sdk/react-native";\nimport "./index";\n')
    port = free_port(23836)
    env = dict(os.environ, NODE_OPTIONS="", GLINT_URL=c.glint, GLINT_PROJECT="check-rn", CI="1", EXPO_OFFLINE="1", EXPO_NO_TELEMETRY="1")
    p = c.start([os.path.join(dest, "node_modules/.bin/expo"), "start", "--port", str(port)], dest, env, log)
    metro = f"http://127.0.0.1:{port}"
    checks: List[Tuple[bool, str]] = []
    if not wait_http(metro + "/status", 120, p):
        c.stop(p)
        return "fail", [(False, "Metro started (see react-native.log)")], ""
    _, dev = get(metro + "/index.bundle?platform=ios&dev=true&minify=false", timeout=600)
    core = os.path.join(SDKS, "js/src/react-native-core.js")
    checks.append((f'"{core}").install(' in dev and '"./Devtools/getDevServer"' in dev and f'"cwd": "{dest}"' in dev, "a development bundle runs the device module after InitializeCore"))
    _, android = get(metro + "/index.bundle?platform=android&dev=true&minify=false", timeout=600)
    checks.append((f'"{core}").install(' in android and '"../Utilities/Platform"' in android, "so does an Android development bundle"))
    status, release = get(metro + "/index.bundle?platform=ios&dev=false&minify=true", timeout=600)
    checks.append((status == 200 and len(release) > 10000 and "glint-react-native/" not in release and "react-native-core" not in release, "a release bundle has nothing of Glint"))
    _, manual_dev = get(metro + "/manual.bundle?platform=ios&dev=true&minify=false", timeout=600)
    status, manual_rel = get(metro + "/manual.bundle?platform=ios&dev=false&minify=true", timeout=600)
    checks.append(("glint-sdk/src/react-native.js" in manual_dev or "sdks/js/src/react-native.js" in manual_dev, "import 'glint-sdk/react-native' bundles the module in development"))
    checks.append((status == 200 and "glint-react-native/" not in manual_rel and "react-native-core" not in manual_rel, "and leaves nothing of Glint in a release bundle"))
    get(metro + "/broken.bundle?platform=ios&dev=true", timeout=300)
    get(metro + "/unresolved.bundle?platform=ios&dev=true", timeout=300)
    evs = c.wait("check-rn", lambda e: sum(x["kind"] == "core.exception" for x in e) >= 2)
    exc = [e for e in evs if e["kind"] == "core.exception"]
    syntax = [e for e in exc if e["payload"].get("class") == "SyntaxError"]
    checks.append((len(syntax) == 1 and syntax[0]["origin"].get("file", "").endswith("/broken.js") and syntax[0]["origin"].get("line") == 2, "a syntax error arrives once from Metro, with file and line"))
    unres = [e for e in exc if "does-not-exist" in e["payload"].get("message", "")]
    checks.append((len(unres) == 1 and unres[0]["origin"].get("file", "").endswith("/unresolved.js") and unres[0]["origin"].get("line") == 1, "an import that does not resolve arrives with its line"))
    # A phone on Wi-Fi asks Metro for glintd's phones listener: off, then on with a token, then off.
    def phones() -> Dict[str, Any]:
        st, body = get(metro + "/glint/devices", timeout=10)
        try:
            return json.loads(body) if st == 200 else {"status": st}
        except ValueError:
            return {"status": st}
    before = phones()
    phones_port = free_port(23822)
    req = urllib.request.Request(c.glint + "/v1/devices", data=json.dumps({"enabled": True, "port": phones_port}).encode(), headers={"x-glint": "1", "content-type": "application/json"})
    on_state = json.loads(urllib.request.urlopen(req, timeout=10).read())
    during = phones()
    req = urllib.request.Request(c.glint + "/v1/devices", data=b'{"enabled": false}', headers={"x-glint": "1", "content-type": "application/json"})
    urllib.request.urlopen(req, timeout=10).read()
    after = phones()
    checks.append((before == {"enabled": False} and during.get("token") == on_state.get("token") and during.get("port") == phones_port and after == {"enabled": False}, "Metro tells a phone whether glintd's phones listener is on, with its port and token"))
    c.stop(p)

    # The device side, against the same glintd.
    out = subprocess.run(["node", os.path.join(SDKS, "js/test/react-native.mjs"), "--glint", c.glint, "--project", "check-rn-app"], capture_output=True, text=True, env=dict(os.environ, NODE_OPTIONS=""), timeout=60)
    try:
        device = json.loads(out.stdout.strip().splitlines()[-1])
    except (ValueError, IndexError):
        device = {"run": None, "results": [[False, "the device check ran: " + (out.stderr or out.stdout)[-300:]]]}
    checks += [(bool(ok), "device: " + what) for ok, what in device["results"] if not ok]
    evs = c.wait("check-rn-app", lambda e: sum(x["kind"] == "core.exception" for x in e) >= 4)
    run_evs = [e for e in evs if e.get("run") == device["run"]]
    host = {e["origin"].get("host") for e in run_evs}
    checks.append((host == {"iOS 18.2 simulator (iPhone)"}, f"every event of the app's run names the device ({', '.join(sorted(map(str, host)))})"))
    fatal = [e for e in run_evs if e["kind"] == "core.exception" and e.get("meta", {}).get("label") == "fatal"]
    checks.append((len(fatal) == 1 and fatal[0]["payload"]["frames"][0]["file"] == "/proj/App.js", "an uncaught error arrives with symbolicated frames"))
    checks.append((any(e.get("meta", {}).get("label") == "unhandled rejection" for e in run_evs), "an unhandled rejection arrives"))
    checks.append((any(e.get("meta", {}).get("label") == "request" and "→ 500" in e["payload"]["message"] for e in run_evs), "a failed request arrives"))
    checks.append((any(e["kind"] == "core.value" for e in run_evs), "glint() markers arrive"))
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, "no simulator started; Metro and the device module checked"


def laravel(c: Checker) -> Result:
    if not (shutil.which("php") and shutil.which("composer")):
        return "skip", [], "php or composer missing"
    dest = os.path.join(c.work, "laravel")
    log = os.path.join(c.work, "laravel.log")
    plain = dict(os.environ, PHP_INI_SCAN_DIR="")
    plain.pop("PHP_INI_SCAN_DIR")
    if not os.path.isfile(os.path.join(dest, "artisan")):
        # Composer's cache stays in the work folder: when downloads fall back to git clones
        # (a rejected GitHub token does that), the clones take gigabytes.
        composer = dict(plain, COMPOSER_CACHE_DIR=os.path.join(c.work, "composer-cache"))
        if not run(["composer", "create-project", "--no-interaction", "--prefer-dist", "laravel/laravel", dest], c.work, env=composer, log=log, timeout=1800):
            return "skip", [], "`composer create-project laravel/laravel` failed (see laravel.log)"
    shutil.copytree(os.path.join(HERE, "laravel"), dest, dirs_exist_ok=True)
    db = os.path.join(dest, "database/database.sqlite")
    open(db, "a").close()
    env_file = os.path.join(dest, ".env")
    lines = [ln for ln in open(env_file).read().splitlines() if not ln.startswith(("DB_", "QUEUE_CONNECTION=", "APP_ENV="))]
    lines += ["APP_ENV=local", "DB_CONNECTION=sqlite", f"DB_DATABASE={db}", "QUEUE_CONNECTION=database"]
    with open(env_file, "w") as f:
        f.write("\n".join(lines) + "\n")
    php = ["php"]
    if not any(m.endswith("_create_jobs_table.php") for m in os.listdir(os.path.join(dest, "database/migrations"))):
        run(php + ["artisan", "queue:table"], dest, env=plain, log=log)
    if not run(php + ["artisan", "migrate", "--force"], dest, env=plain, log=log):
        return "fail", [(False, "artisan migrate failed (see laravel.log)")], ""
    project = "check-laravel"
    env = c.env(project)
    port = free_port(8784)
    p = c.start(php + ["artisan", "serve", f"--port={port}"], dest, env, log)
    base = f"http://127.0.0.1:{port}"
    if not wait_http(base + "/orders/ada", 90, p):
        return "fail", [(False, "artisan serve did not start (see laravel.log)")], ""
    for path in ("/orders/ada", "/orders/ada", "/boom", "/upstream", "/ship/ada"):
        get(base + path)
    run(php + ["artisan", "queue:work", "--once", "--stop-when-empty", "--tries=1"], dest, env=env, log=log, timeout=60)
    evs = c.wait(project, lambda e: len(roots(e, "Laravel")) >= 5 and roots(e, "Laravel job"))
    c.stop(p)
    controller = os.path.join(dest, "app/Http/Controllers/OrderController.php")
    checks = common(evs, "Laravel", controller, "/orders/", "/boom")
    logs = [e for e in evs if e["kind"] == "core.log" and "has" in e["payload"].get("message", "")]
    checks.append((bool(logs) and (logs[0].get("origin") or {}).get("file") == controller, "Log:: records arrive with their line"))
    order_root = next((r for r in roots(evs, "Laravel") if r["payload"].get("route") == "/orders/{customer}"), None)
    checks.append((order_root is not None and "OrderController@index" in (order_root["payload"].get("action") or ""), "the summary names the route and the controller action"))
    job = next(iter(roots(evs, "Laravel job")), None)
    checks.append((job is not None and (job.get("meta") or {}).get("level") == "error" and job["payload"].get("status") == "failed", "a failed queue job is a run with a failed summary"))
    if job is not None:
        kids = [e for e in evs if e.get("parent") == job["id"]]
        checks.append((any(e["kind"] == "sql.query" for e in kids) and any(e["kind"] == "core.exception" for e in kids), "the job's SQL and exception nest under it"))
        checks.append((all(job["run"] != r["run"] for r in roots(evs, "Laravel")), "the job runs apart from the requests"))
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


# ---------------------------------------------------------------- Electron


def electron_app(c: Checker, name: str) -> Optional[str]:
    """The app with its node_modules and the Electron binary (which npm leaves to the first run)."""
    dest = npm_app(c, name)
    if dest is None:
        return None
    if not os.path.isfile(os.path.join(dest, "node_modules/electron/path.txt")):
        if not run(["node", "node_modules/electron/install.js"], dest, env=dict(os.environ, NODE_OPTIONS=""), log=os.path.join(c.work, "npm.log")):
            return None
    return dest


def glint_binary() -> Optional[str]:
    target = os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target")
    for path in (os.environ.get("GLINT_CLI"), os.path.join(target, "release/glint"), os.path.join(target, "debug/glint"), os.path.join(ROOT, "target/release/glint")):
        if path and os.path.isfile(path) and os.access(path, os.X_OK):
            return path
    return None


def leftovers(dest: str) -> List[str]:
    """Processes still running from the app's folder."""
    out = subprocess.run(["ps", "-A", "-o", "pid=,command="], capture_output=True, text=True).stdout
    return [line.strip() for line in out.splitlines() if dest in line]


def glint_run(c: Checker, dest: str, project: str, cmd: List[str], seconds: int, **env: str) -> Tuple[int, str, float]:
    """`glint run` on the app: exit status, what it printed on stderr, how long it took."""
    glint = glint_binary()
    assert glint, "no glint binary"
    e = c.env(project, **env)
    e.pop("GLINT_ELECTRON_HIDDEN", None)
    t = time.time()
    with open(os.path.join(c.work, f"{project}.log"), "a") as log:
        p = subprocess.run([glint, "--url", c.glint, "run", "--timeout", str(seconds), "-p", project, "--", *cmd], cwd=dest, env=e, stdout=log, stderr=subprocess.PIPE, text=True, timeout=seconds + 60)
        log.write(p.stderr)
    return p.returncode, p.stderr, time.time() - t


def by_label(evs: List[Dict[str, Any]], label: str) -> List[Dict[str, Any]]:
    return [e for e in evs if (e.get("meta") or {}).get("label") == label]


def thread(e: Dict[str, Any]) -> str:
    return (e.get("origin") or {}).get("thread", "")


def at(e: Optional[Dict[str, Any]]) -> str:
    o = (e or {}).get("origin") or {}
    return f"{os.path.basename(o.get('file', '')) or 'no file'}:{o.get('line')}"


def exception(evs: List[Dict[str, Any]], where: str, file: str, cls: str = "TypeError") -> Optional[Dict[str, Any]]:
    return next((e for e in evs if e["kind"] == "core.exception" and e["payload"].get("class") == cls and thread(e) == where and (e.get("origin") or {}).get("file", "").endswith(file)), None)


def frame_vars(e: Optional[Dict[str, Any]]) -> Dict[str, Any]:
    frames = ((e or {}).get("payload") or {}).get("frames") or []
    return next((f.get("vars") for f in frames if f.get("vars")), None) or {}


def electron(c: Checker) -> Result:
    dest = electron_app(c, "electron")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` or the Electron download failed (see npm.log)"
    checks: List[Tuple[bool, str]] = []
    # 1. `electron .` as a developer starts it, with the shim in NODE_OPTIONS. Hidden all the
    # same, so the check never opens windows on your screen; the app quits after 6 s.
    project = "check-electron"
    user_data = os.path.join(c.work, "electron-user-data")
    env = c.env(project, GLINT_ELECTRON_HIDDEN="1", GLINT_ELECTRON_USER_DATA=user_data, EXAMPLE_QUIT_AFTER="6")
    p = c.start([os.path.join(dest, "node_modules/.bin/electron"), "."], dest, env, os.path.join(c.work, "electron.log"))
    try:
        p.wait(60)
    except subprocess.TimeoutExpired:
        c.stop(p)
        checks.append((False, "the app did not quit on its own (see electron.log)"))
    evs = c.wait(project, lambda e: sum(x["kind"] == "core.exception" for x in e) >= 4, 15)
    checks.append((bool([e for e in by_label(evs, "Electron main") if thread(e) == "main"]), "the main process is a run named Electron main"))
    main = exception(evs, "main", "main.js")
    checks.append((main is not None and "state" in frame_vars(main), f"the main process's uncaught TypeError points at main.js with its values ({at(main)}, {sorted(frame_vars(main))})"))
    rej = next((e for e in by_label(evs, "unhandled rejection") if e["kind"] == "core.exception"), None)
    checks.append((rej is not None and (rej.get("origin") or {}).get("file", "").endswith("main.js"), f"the unhandled rejection in the main process arrives ({at(rej)})"))
    util = exception(evs, "utility", "worker.js")
    checks.append((util is not None and "line" in frame_vars(util), f"the utility process's crash points at worker.js with its values ({at(util)})"))
    checks.append((bool(by_label(evs, "Electron utility: worker.js")), "the utility process is a run named after its script"))
    page = [e for e in evs if thread(e) == "renderer"]
    rex = exception(page, "renderer", "renderer.js")
    checks.append((rex is not None, f"the page's uncaught TypeError arrives from the renderer under a strict CSP ({at(rex)})"))
    checks.append((bool(by_label(page, "Electron renderer: index.html")), "the renderer is a run named after its page"))
    checks.append((any(e["kind"] == "core.log" and "draft order" in e["payload"].get("message", "") for e in page), "console.error in the page arrives"))
    req = next((e for e in page if "127.0.0.1:9/api/orders" in e["payload"].get("message", "")), None)
    checks.append((req is not None and (req.get("origin") or {}).get("file", "").endswith("renderer.js"), f"the page's failed request arrives with the line that made it ({at(req)})"))
    checks.append((len({e["run"] for e in evs if thread(e)}) >= 3, "main, renderer and utility process are runs of their own"))
    status, body = get(f"{c.glint}/v1/runs?project={project}")
    names = {r.get("name") for r in json.loads(body).get("runs", [])} if status == 200 else set()
    checks.append(({"Electron main", "Electron renderer: index.html"} <= names, f"Glint lists the runs by process ({', '.join(sorted(n for n in names if n)) or 'none'})"))

    # 2. `glint run`: hidden, stopped at the time limit, a summary, nothing left running.
    if glint_binary() is None:
        return "pass" if all(ok for ok, _ in checks) else "fail", checks, "glint run not checked: no glint binary (cargo build --release -p glint-cli)"
    code, err, took = glint_run(c, dest, "check-electron-run", [os.path.join(dest, "node_modules/.bin/electron"), "."], 12)
    checks.append((code == 1 and "stopped at the time limit" in err, f"glint run stops the app at the time limit and exits 1 for its failures (exit {code}, {took:.0f} s)"))
    checks.append((all(s in err for s in ("main, main.js", "renderer, renderer.js", "utility, worker.js")), "its summary names each failure with its process and line"))
    left = leftovers(dest)
    checks.append((not left, f"nothing of the app is left running ({len(left)} processes)"))
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


def electron_vite(c: Checker) -> Result:
    dest = electron_app(c, "electron-vite")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` or the Electron download failed (see npm.log)"
    if glint_binary() is None:
        return "skip", [], "no glint binary (cargo build --release -p glint-cli)"
    port = free_port(8787)
    project = "check-electron-vite"
    code, err, took = glint_run(c, dest, project, [os.path.join(dest, "node_modules/.bin/electron-vite"), "dev"], 25, EXAMPLE_PORT=str(port))
    evs = c.wait(project, lambda e: sum(x["kind"] == "core.exception" for x in e) >= 2, 5)
    checks: List[Tuple[bool, str]] = []
    main = exception(evs, "main", "out/main/index.js")
    checks.append((main is not None and "prefs" in frame_vars(main), f"the main process's uncaught TypeError arrives with its values ({at(main)})"))
    page = exception(evs, "renderer", "main.js")
    checks.append((page is not None and f"127.0.0.1:{port}" in (page.get("origin") or {}).get("file", ""), f"the page from Vite's dev server reports its uncaught TypeError ({at(page)})"))
    checks.append((bool(by_label(evs, f"Electron renderer: 127.0.0.1:{port}")), "the renderer is a run named after its dev server page"))
    checks.append((code == 1 and "main, index.js" in err and "renderer, main.js" in err, f"glint run sums both failures up and exits 1 (exit {code}, {took:.0f} s)"))
    left = leftovers(dest)
    checks.append((not left, f"electron-vite, Vite and Electron are all stopped ({len(left)} processes left)"))
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


# ---------------------------------------------------------------- test runners


def test_checks(evs: List[Dict[str, Any]], runner: str, test_file: str, failed: int, passed: int, total_name: str) -> List[Tuple[bool, str]]:
    """Each failing test with its name, file:line, expected and actual; one summary; one run."""
    fails = [e for e in evs if e["kind"] == "core.exception" and (e.get("meta") or {}).get("label") == "test failed"]
    sums = [e for e in evs if e["kind"] == "core.measure" and isinstance(e["payload"].get("test"), dict)]
    t = sums[-1]["payload"]["test"] if sums else {}
    adds = next((e for e in fails if total_name in e["payload"]["test"].get("name", "")), None)
    at = (adds or {}).get("payload", {}).get("test", {})
    runs = {e["run"] for e in fails + sums}
    return [
        (len(fails) == failed, f"each failing test arrives once ({len(fails)} of {failed})"),
        (bool(at.get("file", "").endswith(test_file)) and bool(at.get("line")), f"with the test file and line ({os.path.basename(at.get('file', '')) or 'none'}:{at.get('line')})"),
        (at.get("expected") is not None and at.get("actual") is not None, f"expected and actual of the failed comparison ({at.get('expected')!r} vs {at.get('actual')!r})"),
        (len(sums) == 1 and t.get("runner", "").startswith(runner) and t.get("failed") == failed and t.get("passed") == passed and t.get("skipped") == 1, f"one summary with the counts ({sums[-1]['payload']['name'] if sums else 'none'})"),
        (len(runs) == 1, f"failures and summary in one run ({len(runs)} runs)"),
    ]


def handled_check(evs: List[Dict[str, Any]], what: str) -> Tuple[bool, str]:
    h = [e for e in evs if (e.get("meta") or {}).get("handled")]
    return bool(h), f"{what} arrives marked handled ({len(h)} found)"


def run_tests(c: Checker, project: str, cmd: List[str], cwd: str, name: str, **env: str) -> List[Dict[str, Any]]:
    run(cmd, cwd, env=c.env(project, **env), log=os.path.join(c.work, f"{name}.log"), timeout=600)
    return c.wait(project, lambda e: any(x["kind"] == "core.measure" and isinstance(x["payload"].get("test"), dict) for x in e), 20)


def pytest_check(c: Checker) -> Result:
    py = python_env(c, ["pytest"])
    if py is None:
        return "skip", [], "python3 missing or `pip install pytest` failed (see pip.log)"
    here = os.path.join(HERE, "pytest")
    evs = run_tests(c, "check-pytest", [py, "-m", "pytest", "-q", "-p", "no:cacheprovider"], here, "pytest")
    checks = test_checks(evs, "pytest", "test_cart.py", 3, 2, "test_total")
    checks.append(handled_check(evs, "the job's logger.exception()"))
    # unittest on its own: python -m unittest
    evs = run_tests(c, "check-unittest", [py, "-m", "unittest", "test_cart.CartCase"], here, "unittest")
    u = [e for e in evs if (e.get("meta") or {}).get("label") == "test failed"]
    s = [e for e in evs if e["kind"] == "core.measure"]
    checks.append((len(u) == 1 and u[0]["payload"]["test"].get("expected") is not None and bool(s), f"python -m unittest: the failure with expected and actual, and a summary ({len(u)} failures, {len(s)} summaries)"))
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


def jest_check(c: Checker) -> Result:
    dest = npm_app(c, "jest")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` failed (see npm.log)"
    evs = run_tests(c, "check-jest", [os.path.join(dest, "node_modules/.bin/jest"), "--ci"], dest, "jest")
    checks = test_checks(evs, "jest", "cart.test.js", 2, 2, "adds up")
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


def vitest_check(c: Checker) -> Result:
    dest = npm_app(c, "vitest")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` failed (see npm.log)"
    evs = run_tests(c, "check-vitest", [os.path.join(dest, "node_modules/.bin/vitest"), "run"], dest, "vitest")
    checks = test_checks(evs, "vitest", "cart.test.js", 2, 1, "adds up")
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


def mocha_check(c: Checker) -> Result:
    dest = npm_app(c, "mocha")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` failed (see npm.log)"
    evs = run_tests(c, "check-mocha", [os.path.join(dest, "node_modules/.bin/mocha")], dest, "mocha")
    checks = test_checks(evs, "mocha", "cart.spec.js", 2, 1, "adds up")
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


def nodetest_check(c: Checker) -> Result:
    if not shutil.which("node"):
        return "skip", [], "node missing"
    here = os.path.join(HERE, "nodetest")
    evs = run_tests(c, "check-nodetest", ["node", "--test"], here, "nodetest")
    checks = test_checks(evs, "node:test", "cart.test.js", 2, 1, "adds up")
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


def playwright_check(c: Checker) -> Result:
    dest = npm_app(c, "playwright")
    if dest is None:
        return "skip", [], "node or npm missing" if not (shutil.which("node") and shutil.which("npm")) else "`npm install` failed (see npm.log)"
    evs = run_tests(c, "check-playwright", [os.path.join(dest, "node_modules/.bin/playwright"), "test"], dest, "playwright")
    checks = test_checks(evs, "playwright", "cart.spec.js", 1, 1, "total is wrong")
    flaky = [e for e in evs if e["kind"] == "core.measure" and isinstance(e["payload"].get("test"), dict)]
    checks.append((bool(flaky) and flaky[-1]["payload"]["test"].get("flaky") == 1, "the test that passes on its retry is flaky, not failed"))
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


def phpunit_check(c: Checker) -> Result:
    if not (shutil.which("php") and shutil.which("composer")):
        return "skip", [], "php or composer missing"
    dest = os.path.join(c.work, "phpunit")
    if not os.path.isdir(dest):
        shutil.copytree(os.path.join(HERE, "phpunit"), dest)
    if not os.path.isdir(os.path.join(dest, "vendor")) and not run(["composer", "install", "-q", "--no-interaction"], dest, env=dict(os.environ, PHP_INI_SCAN_DIR=""), log=os.path.join(c.work, "composer.log")):
        return "skip", [], "`composer install` failed (see composer.log)"
    evs = run_tests(c, "check-phpunit", ["php", "vendor/bin/phpunit"], dest, "phpunit")
    checks = test_checks(evs, "phpunit", "CartTest.php", 2, 2, "testTotal")
    checks.append(handled_check(evs, "the job's Monolog error"))
    return "pass" if all(ok for ok, _ in checks) else "fail", checks, ""


FRAMEWORKS: Dict[str, Callable[[Checker], Result]] = {
    "laravel": laravel,
    "django": django,
    "flask": flask,
    "fastapi": fastapi,
    "express": express,
    "prisma": prisma,
    "nextjs": nextjs,
    "vite": vite,
    "electron": electron,
    "electron-vite": electron_vite,
    "react-native": react_native,
    "pytest": pytest_check,
    "jest": jest_check,
    "vitest": vitest_check,
    "mocha": mocha_check,
    "nodetest": nodetest_check,
    "playwright": playwright_check,
    "phpunit": phpunit_check,
}


def glintd_binary(arg: Optional[str]) -> Optional[str]:
    target = os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target")
    for path in (arg, os.environ.get("GLINTD"), os.path.join(target, "release/glintd"), os.path.join(target, "debug/glintd"), os.path.join(ROOT, "target/release/glintd"), os.path.join(ROOT, "target/debug/glintd"), shutil.which("glintd")):
        if path and os.path.isfile(path) and os.access(path, os.X_OK):
            return path
    return None


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("frameworks", nargs="*", help=f"some of: {', '.join(FRAMEWORKS)} (default: all)")
    ap.add_argument("--keep", metavar="DIR", help="work folder to keep and reuse (apps, venv, node_modules)")
    ap.add_argument("--glintd", metavar="PATH", help="glintd binary (default: target/release/glintd, then $GLINTD)")
    ap.add_argument("--port", type=int, default=23779, help="port for the sandbox glintd (default: 23779, or a free one)")
    args = ap.parse_args()
    names = args.frameworks or list(FRAMEWORKS)
    unknown = [n for n in names if n not in FRAMEWORKS]
    if unknown:
        ap.error(f"unknown framework {', '.join(unknown)}; choose from {', '.join(FRAMEWORKS)}")

    binary = glintd_binary(args.glintd)
    if binary is None:
        print("no glintd binary: run `cargo build --release -p glintd` or pass --glintd", file=sys.stderr)
        return 2
    work = os.path.abspath(args.keep) if args.keep else tempfile.mkdtemp(prefix="glint-frameworks-")
    os.makedirs(work, exist_ok=True)
    port = free_port(args.port)
    glint = f"http://127.0.0.1:{port}"
    home = os.path.join(work, "home")
    shutil.rmtree(home, ignore_errors=True)  # a fresh store each time, also with --keep
    os.makedirs(home)
    daemon_env = dict(os.environ, HOME=home, GLINT_DB=os.path.join(home, "glint.db"), GLINT_ADDR=f"127.0.0.1:{port}", GLINT_OTLP_ADDR="off")
    c = Checker(work, glint)
    daemon = c.start([binary], work, daemon_env, os.path.join(work, "glintd.log"))
    failed = False
    try:
        if not wait_http(glint + "/v1/info", 15, daemon):
            print(f"glintd did not start (see {work}/glintd.log)", file=sys.stderr)
            return 2
        print(f"sandbox glintd {glint}, work folder {work}\n")
        for name in names:
            tty = sys.stdout.isatty()
            if tty:
                print(f"{name}: running…", end="", flush=True)
            try:
                status, checks, note = FRAMEWORKS[name](c)
            except Exception as e:  # noqa: BLE001
                status, checks, note = "fail", [(False, f"the check crashed: {e!r}")], ""
            print(("\r" if tty else "") + f"{name}: {status.upper()}" + (f" ({note})" if note else "") + (" " * 4 if tty else ""))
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
