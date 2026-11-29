"""The request trace (docs/design/request-trace.md): a request's phases, whose code sent each
query, exception and log, and the per-component summary on the root.

    python3 -s -m unittest discover sdks/python/tests

The first tests drive glint._frameworks directly with small modules written to a temporary
folder (one of them under a site-packages folder, standing in for a third-party package), so they
need no framework. The last ones use Django, Flask and FastAPI when the Python running the tests
has them, and are skipped otherwise. Everything goes to a fake glintd in this process.
"""

from __future__ import annotations

import importlib.util
import os
import sys
import time
import unittest
from typing import Any, Dict, List

HERE = os.path.dirname(os.path.abspath(__file__))
SDK = os.path.dirname(HERE)
sys.path.insert(0, HERE)
sys.path.insert(0, SDK)

from test_jobs import JobCase  # noqa: E402

APP = {
    "shop.py": """
        import logging
        from glint import _frameworks as f
        import acme

        def middleware():
            acme.query()

        def order():
            site, component = f.where()
            f._sql("select 1", None, "default", 2.0, 1, None, site, component)
            logging.getLogger("shop").warning("slow order")
            try:
                raise ValueError("bad order")
            except ValueError as e:
                f.report(e)
    """,
    # A third-party package: its file is under a site-packages folder.
    "site-packages/acme/__init__.py": """
        from glint import _frameworks as f

        def query():
            site, component = f.where()
            f._sql("select 2", None, "default", 1.0, 1, None, site, component)
    """,
}

REQUEST = """
    from glint import _frameworks as f
    import shop

    req = f.begin("Test", "GET", "/orders/1", "http://x/orders/1")
    f.phase(req, "middleware")
    shop.middleware()
    f.phase(req, "view shop.order", shop.order)
    f.phase(req, "view shop.order")  # the same phase again is the same phase
    shop.order()
    glint.measure("inner", lambda: glint("deep"))
    f.phase(req, "response")
    f.end(req, 200)
    glint("after")
    print("app ok")
"""


class TraceCase(JobCase):
    STUB = APP

    def run_app(self, code: str, **env: str) -> Any:
        from test_jobs import run

        p = run(code, self.glintd.url, os.pathsep.join([self.stubs, os.path.join(self.stubs, "site-packages")]), **env)
        self.assertEqual(p.returncode, 0, p.stderr)
        return p

    def wait_root(self, name: str) -> Dict[str, Any]:
        self.assertTrue(self.glintd.wait_for(lambda: any(e["kind"] == "core.measure" and e["payload"]["name"] == name for e in self.glintd.events)), [e["payload"].get("name") for e in self.events("core.measure")])
        time.sleep(0.1)
        return self.root_named(name)

    def phases(self, root: Dict[str, Any]) -> List[Dict[str, Any]]:
        """The root's phases in the order they were sent."""
        return [e for e in self.glintd.events if e["kind"] == "core.measure" and e.get("parent") == root["id"]]

    def under(self, phase: Dict[str, Any]) -> List[Dict[str, Any]]:
        return [e for e in self.glintd.events if e.get("parent") == phase["id"]]


class Phases(TraceCase):
    def test_events_nest_under_the_phase_they_ran_in(self) -> None:
        p = self.run_app(REQUEST)
        self.assertIn("app ok", p.stdout)
        root = self.wait_root("GET /orders/1 → 200")
        phases = self.phases(root)
        self.assertEqual([e["payload"]["name"] for e in phases], ["middleware", "view shop.order", "response"])
        middleware, view, response = phases
        for ph in phases:
            self.assertEqual(ph["run"], root["run"])
            self.assertEqual(ph["meta"]["label"], "Test")
            self.assertIsInstance(ph["payload"]["duration_ms"], (int, float))
        self.assertTrue(view["origin"]["file"].endswith("shop.py"), view["origin"])  # the view's own line

        self.assertEqual([e["payload"]["sql"] for e in self.under(middleware)], ["select 2"])
        kinds = sorted(e["kind"] for e in self.under(view))
        self.assertEqual(kinds, ["core.exception", "core.log", "core.measure", "sql.query"])
        self.assertEqual(self.under(response), [])
        inner = next(e for e in self.under(view) if e["kind"] == "core.measure")
        deep = next(e for e in self.events("core.value") if e["payload"]["value"] == "deep")
        self.assertEqual(deep["parent"], inner["id"])  # a measure inside a phase keeps its own children
        after = next(e for e in self.events("core.value") if e["payload"]["value"] == "after")
        self.assertNotEqual(after["run"], root["run"])
        self.assertNotIn("parent", after)

    def test_whose_code_and_the_summary(self) -> None:
        self.run_app(REQUEST)
        root = self.wait_root("GET /orders/1 → 200")
        sql = {e["payload"]["sql"]: e["payload"] for e in self.events("sql.query")}
        self.assertEqual(sql["select 1"]["component"], "app shop")
        self.assertEqual(sql["select 2"]["component"], "package acme")
        log = next(e for e in self.events("core.log") if e["payload"]["message"] == "slow order")
        self.assertEqual(log["payload"]["fields"], {"component": "app shop"})
        exc = self.events("core.exception")[0]
        self.assertEqual(exc["payload"]["context"]["component"], "app shop")
        self.assertEqual(
            root["payload"]["components"],
            [
                {"name": "app shop", "queries": 1, "query_ms": 2.0, "problems": 2},
                {"name": "package acme", "queries": 1, "query_ms": 1.0},
            ],
        )

    def test_an_error_handed_over_later_goes_under_the_phase_it_left(self) -> None:
        self.run_app(
            """
            from glint import _frameworks as f

            req = f.begin("Test", "GET", "/boom", "http://x/boom")
            f.phase(req, "view boom")
            try:
                raise KeyError("gone")
            except KeyError as e:
                req.error = e
                f.phase(req, "response")
                f.report_in_phase(req, e, "view ")
            glint("in the response")
            f.end(req, 500)
            """
        )
        root = self.wait_root("GET /boom → 500")
        view, response = self.phases(root)
        self.assertEqual(self.events("core.exception")[0]["parent"], view["id"])
        self.assertEqual([e["payload"]["value"] for e in self.under(response)], ["in the response"])
        self.assertEqual(root["payload"]["components"], [{"name": "Test", "queries": 0, "problems": 1}])

    def test_no_phases_no_components_when_nothing_happened(self) -> None:
        self.run_app(
            """
            from glint import _frameworks as f
            f.end(f.begin("Test", "GET", "/ping", "http://x/ping"), 200)
            """
        )
        root = self.wait_root("GET /ping → 200")
        self.assertEqual(self.phases(root), [])
        self.assertNotIn("components", root["payload"])

    def test_a_job_root_sums_up_its_components(self) -> None:
        self.run_app(
            """
            from glint import _frameworks as f
            import shop
            job = f.begin_job("Celery", "task", "shop.tasks.mail", "t-1", {}, None)
            shop.order()
            shop.middleware()
            f.end_job(job, "done")
            """
        )
        root = self.wait_root("task shop.tasks.mail")
        self.assertEqual(root["payload"]["components"][0], {"name": "app shop", "queries": 1, "query_ms": 2.0, "problems": 2})
        self.assertEqual(self.events("sql.query")[0]["parent"], root["id"])

    def test_off_and_production_send_nothing(self) -> None:
        for env in ({"GLINT_FRAMEWORKS": "off"}, {"APP_ENV": "production", "GLINT_ENABLED": ""}):
            p = self.run_app(REQUEST, **env)
            self.assertIn("app ok", p.stdout)
        time.sleep(0.3)
        # no request, so no phases and no root (the stand-in's direct _sql calls are not hooks:
        # with frameworks off nothing calls them)
        self.assertFalse([e for e in self.events("core.measure") if e["payload"]["name"] in ("middleware", "GET /orders/1 → 200")])
        inner = {e["id"] for e in self.events("core.measure") if e["payload"]["name"] == "inner"}
        self.assertFalse([e for e in self.glintd.events if e.get("parent") and e["parent"] not in inner])


class Components(unittest.TestCase):
    def setUp(self) -> None:
        from glint import _frameworks

        self.f = _frameworks

    def test_names(self) -> None:
        f = self.f
        sp = os.path.join(os.sep, "x", "lib", "python3.12", "site-packages")
        self.assertEqual(f.component_of(os.path.join(sp, "rest_framework", "views.py")), "package rest_framework")
        self.assertEqual(f.component_of(os.path.join(sp, "six.py")), "package six")
        self.assertIsNone(f.component_of(os.path.join(sp, "django", "db", "models", "query.py")))
        self.assertIsNone(f.component_of(os.path.join(sp, "sqlalchemy", "engine", "base.py")))
        self.assertIsNone(f.component_of(os.__file__))
        self.assertIsNone(f.component_of(f.__file__))
        self.assertIsNone(f.component_of("<string>"))
        self.assertIsNone(f.component_of(os.path.join(os.getcwd(), "<stdin>")))
        self.assertEqual(f.component_of(os.path.join(HERE, "test_trace.py")), "app test_trace")

    def test_never_raises(self) -> None:
        f = self.f
        f.phase(None, "x")
        f.phase(object(), "x")
        f.tally("app x", 1, 1.0, 1)  # no request: nothing to count into
        self.assertIsNone(f.components(object(), "X"))
        self.assertFalse(f.in_phase(object(), "view "))
        self.assertEqual(f._phase_of("some-id"), "some-id")
        self.assertIsNone(f.exception_component([{"nope": 1}, None]))
        self.assertIsNone(f.component_of(None))  # type: ignore[arg-type]

    def test_phases_are_bounded(self) -> None:
        f = self.f
        req = f._Req("Test", "GET", "/", "http://x/")
        f._config.settings.enabled, was = False, f._config.settings.enabled  # nothing is sent
        try:
            for i in range(100):
                f.phase(req, "p%d" % i)
        finally:
            f._config.settings.enabled = was
        self.assertEqual(len(req.marks), f.MAX_PHASES)


def real(*modules: str) -> bool:
    return all(importlib.util.find_spec(m) for m in modules)


@unittest.skipUnless(real("django"), "django is not installed")
class RealDjango(TraceCase):
    STUB = {
        **APP,
        "mysite/__init__.py": "",
        "mysite/settings.py": """
            SECRET_KEY = "x"
            DEBUG = False
            ALLOWED_HOSTS = ["*"]
            ROOT_URLCONF = "mysite.urls"
            INSTALLED_APPS = ["django.contrib.contenttypes", "orders"]
            MIDDLEWARE = ["acme_mw.Middleware"]
            DATABASES = {"default": {"ENGINE": "django.db.backends.sqlite3", "NAME": ":memory:"}}
            TEMPLATES = [{"BACKEND": "django.template.backends.django.DjangoTemplates", "APP_DIRS": True}]
        """,
        "mysite/urls.py": """
            from django.urls import path
            from orders import views
            urlpatterns = [path("orders/<int:id>", views.order), path("boom", views.boom)]
        """,
        "orders/__init__.py": "",
        "orders/apps.py": """
            from django.apps import AppConfig
            class OrdersConfig(AppConfig):
                name = "orders"
                label = "shop"
        """,
        "orders/views.py": """
            from django.db import connection
            from django.shortcuts import render

            def order(request, id):
                with connection.cursor() as c:
                    c.execute("select %s", [id])
                return render(request, "orders/order.html", {"id": id})

            def boom(request):
                raise ValueError("no such order")
        """,
        "orders/templates/orders/order.html": "<h1>{{ id }}</h1>{% include 'orders/footer.html' %}",
        "orders/templates/orders/footer.html": "<footer></footer>",
        "site-packages/acme_mw/__init__.py": """
            from django.db import connection

            class Middleware:
                def __init__(self, get_response):
                    self.get_response = get_response

                def __call__(self, request):
                    with connection.cursor() as c:
                        c.execute("select 'acme'")
                    return self.get_response(request)
        """,
    }

    def test_phases_components_and_the_error_in_the_view(self) -> None:
        self.run_app(
            """
            import os, django
            os.environ["DJANGO_SETTINGS_MODULE"] = "mysite.settings"
            django.setup()
            from django.test import Client
            c = Client(raise_request_exception=False)
            assert c.get("/orders/7").status_code == 200
            assert c.get("/boom").status_code == 500
            """
        )
        root = self.wait_root("GET /orders/<int:id> → 200 · orders.views.order")
        phases = self.phases(root)
        self.assertEqual([e["payload"]["name"] for e in phases], ["middleware", "view orders.views.order", "render orders/order.html", "response middleware"])
        mw, view = phases[0], phases[1]
        self.assertEqual([(e["payload"]["sql"], e["payload"]["component"]) for e in self.under(mw) if e["kind"] == "sql.query"], [("select 'acme'", "package acme_mw")])
        self.assertEqual([(e["payload"]["sql"], e["payload"]["component"]) for e in self.under(view) if e["kind"] == "sql.query"], [("select %s", "app shop")])
        self.assertEqual(root["payload"]["components"][0]["queries"], 1)
        self.assertEqual({c["name"] for c in root["payload"]["components"]}, {"app shop", "package acme_mw"})

        bad = self.wait_root("GET /boom → 500 · orders.views.boom")
        bad_view = next(e for e in self.phases(bad) if e["payload"]["name"] == "view orders.views.boom")
        exc = self.events("core.exception")[0]
        self.assertEqual(exc["parent"], bad_view["id"])
        self.assertEqual(exc["payload"]["context"]["component"], "app shop")


@unittest.skipUnless(real("flask", "sqlalchemy"), "flask or sqlalchemy is not installed")
class RealFlask(TraceCase):
    STUB = {
        **APP,
        "shopapp.py": """
            from flask import Flask, render_template_string
            from sqlalchemy import create_engine, text

            engine = create_engine("sqlite://")
            app = Flask(__name__)

            @app.before_request
            def user():
                with engine.connect() as c:
                    c.execute(text("select 'user'"))

            @app.route("/orders/<int:id>")
            def order(id):
                with engine.connect() as c:
                    c.execute(text("select :id"), {"id": id})
                return render_template_string("<h1>{{ id }}</h1>", id=id)

            @app.route("/boom")
            def boom():
                raise ValueError("no such order")
        """,
    }

    def test_phases_components_and_the_error_in_the_view(self) -> None:
        self.run_app(
            """
            from shopapp import app
            c = app.test_client()
            assert c.get("/orders/7").status_code == 200
            assert c.get("/boom").status_code == 500
            """
        )
        root = self.wait_root("GET /orders/<int:id> → 200 · order")
        phases = self.phases(root)
        self.assertEqual([e["payload"]["name"] for e in phases], ["before request", "view order", "render template", "after request", "teardown"])
        self.assertEqual([e["payload"]["sql"] for e in self.under(phases[0])], ["select 'user'"])
        self.assertEqual([(e["payload"]["sql"], e["payload"]["component"]) for e in self.under(phases[1])], [("select ?", "app shopapp")])
        self.assertEqual(root["payload"]["components"], [{"name": "app shopapp", "queries": 2, "query_ms": root["payload"]["components"][0]["query_ms"]}])

        bad = self.wait_root("GET /boom → 500 · boom")
        view = next(e for e in self.phases(bad) if e["payload"]["name"] == "view boom")
        self.assertEqual(self.events("core.exception")[0]["parent"], view["id"])


@unittest.skipUnless(real("fastapi", "httpx"), "fastapi or httpx is not installed")
class RealFastAPI(TraceCase):
    STUB = {
        **APP,
        "api.py": """
            from fastapi import Depends, FastAPI
            import shop

            app = FastAPI()

            def user():
                shop.middleware()  # a query from the acme package
                return "ann"

            @app.get("/orders/{id}")
            def order(id: int, who: str = Depends(user)):
                shop.order()
                return {"id": id, "who": who}

            @app.get("/boom")
            async def boom():
                raise KeyError("missing")
        """,
    }

    def test_phases_components_and_the_error_in_the_endpoint(self) -> None:
        self.run_app(
            """
            from fastapi.testclient import TestClient
            from api import app
            c = TestClient(app, raise_server_exceptions=False)
            assert c.get("/orders/7").status_code == 200
            assert c.get("/boom").status_code == 500
            """
        )
        root = self.wait_root("GET /orders/{id} → 200 · api.order")
        phases = self.phases(root)
        self.assertEqual([e["payload"]["name"] for e in phases], ["middleware", "dependencies", "endpoint api.order", "response"])
        self.assertEqual([e["payload"]["component"] for e in self.under(phases[1]) if e["kind"] == "sql.query"], ["package acme"])
        self.assertEqual([e["payload"]["component"] for e in self.under(phases[2]) if e["kind"] == "sql.query"], ["app shop"])
        self.assertEqual({c["name"] for c in root["payload"]["components"]}, {"app shop", "package acme"})

        bad = self.wait_root("GET /boom → 500 · api.boom")
        endpoint = next(e for e in self.phases(bad) if e["payload"]["name"] == "endpoint api.boom")
        exc = next(e for e in self.events("core.exception") if e["payload"]["class"] == "KeyError")
        self.assertEqual(exc["parent"], endpoint["id"])


if __name__ == "__main__":
    unittest.main()
