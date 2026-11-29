"""Celery tasks and RQ jobs: each one a worker runs is a run of its own, with no code in the app.

    python3 -s -m unittest discover sdks/python/tests

The first tests run against small stand-ins for celery.signals and rq.job (written to a temporary
folder), so they need neither package. The last ones use the real packages when the Python running
the tests has them (celery, and rq with fakeredis), and are skipped otherwise. Everything goes to a
fake glintd in this process, never to a real one.
"""

from __future__ import annotations

import importlib.util
import os
import shutil
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest
from typing import Any, Dict, List

HERE = os.path.dirname(os.path.abspath(__file__))
SDK = os.path.dirname(HERE)
SHIM = os.path.join(os.path.dirname(SDK), "global")
sys.path.insert(0, HERE)

from test_never_hurt import FakeGlintd  # noqa: E402

CELERY_STUB = {
    "celery/__init__.py": "",
    "celery/signals.py": """
        class Signal:
            def __init__(self):
                self.receivers = []

            def connect(self, receiver, sender=None, weak=True, dispatch_uid=None):
                self.receivers.append(receiver)
                return receiver

            def send(self, sender, **kw):
                for r in self.receivers:
                    try:
                        r(signal=self, sender=sender, **kw)
                    except Exception as e:  # Celery logs a receiver's error and goes on
                        print("receiver raised", e)

        task_prerun = Signal()
        task_postrun = Signal()
        task_failure = Signal()
        task_retry = Signal()
    """,
    # What celery.app.trace does around a task, in the same order.
    "celery_worker.py": """
        import logging
        from celery import signals

        class Request:
            def __init__(self, retries=0):
                self.delivery_info = {"routing_key": "mail"}
                self.retries = retries
                self.is_eager = False

        class Task:
            def __init__(self, name, run):
                self.name = name
                self.run = run
                self.request = Request()

        def trace(task, task_id, *args, **kwargs):
            signals.task_prerun.send(sender=task, task_id=task_id, task=task, args=args, kwargs=kwargs)
            state, retval = "SUCCESS", None
            try:
                retval = task.run(*args, **kwargs)
            except Exception as exc:
                state = "FAILURE"
                signals.task_failure.send(sender=task, task_id=task_id, exception=exc, args=args, kwargs=kwargs, traceback=exc.__traceback__, einfo=None)
                logging.getLogger("celery.app.trace").error("Task %s[%s] raised unexpected: %r", task.name, task_id, exc, exc_info=exc)
            finally:
                signals.task_postrun.send(sender=task, task_id=task_id, task=task, args=args, kwargs=kwargs, retval=retval, state=state)
            return retval
    """,
}

RQ_STUB = {
    "rq/__init__.py": "from .job import Job\n",
    "rq/job.py": """
        class Job:
            def __init__(self, func, args=(), kwargs=None, id="job-1", origin="default"):
                self._func = func
                self.func_name = func.__module__ + "." + func.__qualname__
                self.args = args
                self.kwargs = kwargs or {}
                self.id = id
                self.origin = origin

            @property
            def func(self):
                return self._func

            def perform(self):
                self._result = self._func(*self.args, **self.kwargs)
                return self._result
    """,
    # What a work horse does around a job.
    "rq_worker.py": """
        import logging, traceback
        from rq.job import Job

        def work(job):
            try:
                return job.perform()
            except Exception:  # RQ writes the traceback into the message, with no exc_info
                logging.getLogger("rq.worker").error("job %s: exception raised while executing (%s)\\n%s", job.id, job.func_name, traceback.format_exc())
    """,
}

PRELUDE = """
import glint_builtin  # what `glint install` puts in every Python: hooks in on import
from glint import glint
"""


def write_stubs(files: Dict[str, str]) -> str:
    root = tempfile.mkdtemp(prefix="glint-jobs-")
    for rel, body in files.items():
        path = os.path.join(root, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(textwrap.dedent(body))
    return root


def run(code: str, url: str, extra_path: str = "", **env: str) -> "subprocess.CompletedProcess[str]":
    proxies = ("HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy")
    full_env = {k: v for k, v in os.environ.items() if not k.startswith(("GLINT_", "APP_ENV", "NODE_ENV")) and k not in proxies}
    path = [SDK, SHIM] + ([extra_path] if extra_path else [])
    full_env.update(PYTHONPATH=os.pathsep.join(path), GLINT_URL=url, GLINT_ENABLED="1", PYTHONWARNINGS="ignore")
    full_env.update(env)
    # -s: a `glint install` in the user site-packages stays out; this checkout's shim is the one.
    return subprocess.run([sys.executable, "-s", "-c", PRELUDE + textwrap.dedent(code)], env=full_env, capture_output=True, text=True, timeout=60)


class JobCase(unittest.TestCase):
    STUB: Dict[str, str] = {}

    def setUp(self) -> None:
        self.glintd = FakeGlintd()
        self.stubs = write_stubs(self.STUB) if self.STUB else ""

    def tearDown(self) -> None:
        self.glintd.close()
        if self.stubs:
            shutil.rmtree(self.stubs, ignore_errors=True)

    def run_app(self, code: str, **env: str) -> "subprocess.CompletedProcess[str]":
        p = run(code, self.glintd.url, self.stubs, **env)
        self.assertEqual(p.returncode, 0, p.stderr)
        return p

    def events(self, kind: str) -> List[Dict[str, Any]]:
        return [e for e in self.glintd.events if e["kind"] == kind]

    def roots(self, min_count: int) -> List[Dict[str, Any]]:
        self.assertTrue(self.glintd.wait_for(lambda: len(self.events("core.measure")) >= min_count), self.glintd.events)
        return self.events("core.measure")

    def root_named(self, name: str) -> Dict[str, Any]:
        found = [e for e in self.events("core.measure") if e["payload"]["name"] == name]
        self.assertEqual(len(found), 1, [e["payload"]["name"] for e in self.events("core.measure")])
        return found[0]

    def assert_in_run_of(self, event: Dict[str, Any], root: Dict[str, Any]) -> None:
        self.assertEqual(event["run"], root["run"])
        self.assertEqual(event.get("parent"), root["id"])


class CeleryTasks(JobCase):
    STUB = CELERY_STUB

    APP = """
        import logging
        from glint import _frameworks
        from celery_worker import Task, trace

        def send_mail(to, subject=""):
            glint("inside " + to)
            logging.getLogger("shop.mail").warning("sending to %s", to)
            _frameworks._sql("select * from users where email = ?", [to], "default", 1.5, 1, None, {})
            return "sent"

        def charge(order):
            raise ValueError("card declined for order %d" % order)

        glint("before the worker")
        assert trace(Task("shop.tasks.send_mail", send_mail), "id-1", "ann@example.com", subject="hi") == "sent"
        trace(Task("shop.tasks.charge", charge), "id-2", 42)
        print("worker still running")
    """

    def test_each_task_is_a_run_with_its_own_root(self) -> None:
        p = self.run_app(self.APP)
        self.assertIn("worker still running", p.stdout)
        self.roots(2)
        ok = self.root_named("task shop.tasks.send_mail")
        bad = self.root_named("task shop.tasks.charge → failed")

        for root in (ok, bad):
            self.assertTrue(root["run"].startswith("python-job-"), root["run"])
            self.assertEqual(root["meta"]["label"], "Celery task")
        self.assertNotEqual(ok["run"], bad["run"])
        outside = next(e for e in self.events("core.value") if e["payload"]["value"] == "before the worker")
        self.assertNotIn(outside["run"], (ok["run"], bad["run"]))

        self.assertEqual(ok["payload"]["status"], "done")
        self.assertEqual(ok["payload"]["id"], "id-1")
        self.assertEqual(ok["payload"]["queue"], "mail")
        self.assertEqual(ok["payload"]["queries"], 1)
        self.assertIn("args", ok["payload"])
        self.assertIn("kwargs", ok["payload"])
        self.assertNotIn("level", ok.get("meta", {}))
        self.assertEqual(ok["origin"]["fn"], "send_mail")

        self.assertEqual(bad["payload"]["status"], "failed")
        self.assertEqual(bad["meta"]["level"], "error")

    def test_what_a_task_sends_belongs_to_its_run(self) -> None:
        self.run_app(self.APP)
        self.roots(2)
        ok = self.root_named("task shop.tasks.send_mail")
        value = next(e for e in self.events("core.value") if e["payload"]["value"] == "inside ann@example.com")
        log = next(e for e in self.events("core.log") if e["payload"]["message"] == "sending to ann@example.com")
        sql = self.events("sql.query")
        self.assertEqual(len(sql), 1)
        for e in (value, log, sql[0]):
            self.assert_in_run_of(e, ok)

    def test_the_exception_is_reported_once_with_the_task(self) -> None:
        self.run_app(self.APP)
        self.roots(2)
        bad = self.root_named("task shop.tasks.charge → failed")
        self.assertTrue(self.glintd.wait_for(lambda: len(self.events("core.exception")) >= 1))
        time.sleep(0.1)
        excs = self.events("core.exception")
        self.assertEqual(len(excs), 1, excs)  # the worker's own log line of it is the same error
        e = excs[0]
        self.assert_in_run_of(e, bad)
        self.assertEqual(e["payload"]["class"], "ValueError")
        self.assertEqual(e["payload"]["context"]["task"], "shop.tasks.charge")
        self.assertEqual(e["payload"]["context"]["task_id"], "id-2")
        self.assertEqual(e["meta"]["level"], "error")
        self.assertEqual(e["meta"]["label"], "Celery")
        self.assertNotIn("handled", e["meta"])
        self.assertEqual(e["origin"]["fn"], "charge")
        # the worker's INFO and WARNING chatter is not the app's
        self.assertFalse([x for x in self.events("core.log") if x["payload"].get("logger", "").startswith("celery")])

    def test_a_task_run_inline_in_a_request_nests_under_it(self) -> None:
        self.run_app(
            """
            from glint import _frameworks as f
            from celery_worker import Task, trace

            req = f.begin("Test", "POST", "/checkout", "http://x/checkout")
            trace(Task("shop.tasks.send_mail", lambda: glint("inline")), "id-3")
            f.end(req, 200)
            """
        )
        self.roots(2)
        task = self.root_named("task shop.tasks.send_mail")
        request = self.root_named("POST /checkout → 200")
        self.assertEqual(task["run"], request["run"])
        self.assertEqual(task.get("parent"), request["id"])


class RQJobs(JobCase):
    STUB = RQ_STUB

    def test_each_job_is_a_run_and_its_exception_is_reported_once(self) -> None:
        p = self.run_app(
            """
            from glint import _frameworks
            from rq.job import Job
            from rq_worker import work

            def resize(path, width=100):
                glint("resizing " + path)
                _frameworks._sql("update images set done = 1", None, "default", 0.5, 1, None, {})
                return width

            def crop(path):
                raise KeyError(path)

            assert work(Job(resize, ("a.png",), {"width": 64}, id="j-1", origin="images")) == 64
            work(Job(crop, ("b.png",), id="j-2"))
            print("worker still running")
            """
        )
        self.assertIn("worker still running", p.stdout)
        self.roots(2)
        ok = self.root_named("job __main__.resize")
        bad = self.root_named("job __main__.crop → failed")
        self.assertNotEqual(ok["run"], bad["run"])
        self.assertEqual(ok["meta"]["label"], "RQ job")
        self.assertEqual(ok["payload"]["queue"], "images")
        self.assertEqual(ok["payload"]["id"], "j-1")
        self.assertEqual(ok["payload"]["queries"], 1)
        self.assertEqual(bad["meta"]["level"], "error")
        value = next(e for e in self.events("core.value") if e["payload"]["value"] == "resizing a.png")
        self.assert_in_run_of(value, ok)
        self.assert_in_run_of(self.events("sql.query")[0], ok)

        self.assertTrue(self.glintd.wait_for(lambda: len(self.events("core.exception")) >= 1))
        time.sleep(0.1)
        excs = self.events("core.exception")
        self.assertEqual(len(excs), 1, excs)
        self.assert_in_run_of(excs[0], bad)
        self.assertEqual(excs[0]["payload"]["context"], {"job": "__main__.crop", "job_id": "j-2"})
        self.assertEqual(excs[0]["meta"]["label"], "RQ")
        self.assertEqual([e for e in self.events("core.log") if e["meta"]["level"] == "error"], [])  # RQ's own line of it


class NeverHurt(JobCase):
    """The worker runs its tasks exactly as before, whatever Glint finds."""

    STUB = {**CELERY_STUB, **RQ_STUB}

    WORK = """
        from celery_worker import Task, trace
        from rq.job import Job
        from rq_worker import work

        class Odd:  # a task object with nothing Glint looks for
            def __getattr__(self, name):
                if name == "run":
                    return lambda: "odd ok"
                raise RuntimeError("no " + name)

        print(trace(Task("t.ok", lambda: "celery ok"), "id-1"))
        print(trace(Odd(), None))
        print(work(Job(lambda: "rq ok")))
        try:
            Job(lambda: (_ for _ in ()).throw(SystemExit(3))).perform()
        except SystemExit as e:
            print("exit passed through", e.code)
    """

    def test_odd_task_objects_and_exits_change_nothing(self) -> None:
        p = self.run_app(self.WORK)
        self.assertEqual(p.stdout.split("\n")[:4], ["celery ok", "odd ok", "rq ok", "exit passed through 3"], p.stdout)
        self.assertNotIn("receiver raised", p.stdout)
        self.assertFalse(self.events("core.exception"))  # SystemExit is not a failure

    def test_production_and_off_send_nothing(self) -> None:
        for env in ({"APP_ENV": "production", "GLINT_ENABLED": ""}, {"GLINT_ENABLED": "0"}, {"GLINT_FRAMEWORKS": "off"}):
            p = self.run_app(self.WORK, **env)
            self.assertIn("rq ok", p.stdout)
        time.sleep(0.3)
        self.assertEqual(self.events("core.measure"), [])


@unittest.skipUnless(importlib.util.find_spec("celery"), "celery is not installed")
class RealCelery(JobCase):
    def test_eager_tasks(self) -> None:
        self.run_app(
            """
            from celery import Celery

            app = Celery("shop", broker="memory://", backend="cache+memory://")
            app.conf.task_always_eager = True

            @app.task
            def add(x, y):
                glint("adding")
                return x + y

            @app.task
            def boom():
                raise ValueError("boom")

            assert add.delay(2, 3).get() == 5
            boom.delay()
            """
        )
        self.roots(2)
        ok = self.root_named("task shop.add")  # Celery names __main__ tasks after the app
        self.root_named("task shop.boom → failed")
        self.assertEqual(ok["payload"]["args"], [2, 3])
        self.assert_in_run_of(next(e for e in self.events("core.value") if e["payload"]["value"] == "adding"), ok)
        self.assertTrue(self.glintd.wait_for(lambda: len(self.events("core.exception")) >= 1))
        time.sleep(0.1)
        self.assertEqual(len(self.events("core.exception")), 1)


@unittest.skipUnless(importlib.util.find_spec("celery") and importlib.util.find_spec("django"), "celery or django is not installed")
class RealCeleryInDjango(JobCase):
    def test_django_sql_in_a_worker_with_no_request_handler(self) -> None:
        self.run_app(
            """
            import django
            from django.conf import settings

            settings.configure(DATABASES={"default": {"ENGINE": "django.db.backends.sqlite3", "NAME": ":memory:"}})
            django.setup()
            from django.db import connection
            connection.cursor().execute("select 1")  # opened before the first task
            from celery import Celery

            app = Celery("shop", broker="memory://", backend="cache+memory://")
            app.conf.task_always_eager = True

            @app.task
            def count():
                with connection.cursor() as c:
                    c.execute("select %s + 1", [41])
                    return c.fetchone()[0]

            assert count.delay().get() == 42
            """
        )
        root = self.roots(1)[0]
        self.assertEqual(root["payload"]["name"], "task shop.count")
        self.assertEqual(root["payload"]["queries"], 1)
        sql = self.events("sql.query")
        self.assertEqual([e["payload"]["sql"] for e in sql], ["select %s + 1"])
        self.assert_in_run_of(sql[0], root)


@unittest.skipUnless(importlib.util.find_spec("rq") and importlib.util.find_spec("fakeredis"), "rq or fakeredis is not installed")
class RealRQ(JobCase):
    def test_simple_worker(self) -> None:
        tasks = write_stubs({"rq_tasks.py": "def double(n):\n    glint('doubling')\n    return n * 2\n\ndef fail():\n    raise ValueError('nope')\n"})
        self.addCleanup(shutil.rmtree, tasks, True)
        p = run(
            """
            import fakeredis
            from rq import Queue, SimpleWorker
            import rq_tasks

            r = fakeredis.FakeStrictRedis()
            q = Queue("default", connection=r)
            q.enqueue(rq_tasks.double, 21)
            q.enqueue(rq_tasks.fail)
            SimpleWorker([q], connection=r).work(burst=True)
            print("burst done")
            """,
            self.glintd.url,
            tasks,
        )
        self.assertEqual(p.returncode, 0, p.stderr)
        self.roots(2)
        ok = self.root_named("job rq_tasks.double")
        self.root_named("job rq_tasks.fail → failed")
        self.assertEqual(ok["payload"]["args"], [21])
        self.assertTrue(self.glintd.wait_for(lambda: len(self.events("core.exception")) >= 1))
        time.sleep(0.1)
        self.assertEqual(len(self.events("core.exception")), 1)


if __name__ == "__main__":
    unittest.main()


class LogCapture(JobCase):
    def test_logs_respect_the_apps_filters_and_a_hot_loop_is_throttled(self) -> None:
        self.run_app(
            """
            import logging
            from glint import _frameworks as f
            f._attach_logging()
            log = logging.getLogger("shop")
            log.addFilter(lambda r: "noise" not in r.getMessage())
            log.warning("noise the app filters out")
            log.warning("kept")
            off = logging.getLogger("off")
            off.disabled = True
            off.warning("from a disabled logger")
            for i in range(100):
                try:
                    raise ValueError(i)
                except ValueError:
                    log.exception("loop")
            """
        )
        self.assertTrue(self.glintd.wait_for(lambda: any(e["payload"].get("message") == "kept" for e in self.events("core.log"))), self.glintd.events)
        messages = [e["payload"].get("message") for e in self.events("core.log")]
        self.assertNotIn("noise the app filters out", messages)
        self.assertNotIn("from a disabled logger", messages)
        self.assertLessEqual(len(self.events("core.exception")), 20)
