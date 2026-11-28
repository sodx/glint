"""A Flask app with no tracing code at all, run under OpenTelemetry's zero-code agent:

    opentelemetry-instrument python app.py

examples/otel/check.py installs the agent in a temporary venv and points it at a sandbox glintd.

    GET /orders/<id>  200: a sqlite3 query
    GET /boom         500: an exception Flask's instrumentation records on the request span
    GET /logged       200: an error the view caught and logged with logging.exception()
"""

import logging
import os
import sqlite3

from flask import Flask

app = Flask(__name__)
log = logging.getLogger("orders")


def total(order_id: int) -> int:
    # Through a cursor: the sqlite3 instrumentation traces cursors, not `connection.execute()`.
    db = sqlite3.connect(":memory:").cursor()
    db.execute("CREATE TABLE orders (id INTEGER, total INTEGER)")
    db.execute("INSERT INTO orders VALUES (1, 1200)")
    row = db.execute("SELECT total FROM orders WHERE id = ?", (order_id,)).fetchone()
    return row[0] if row else 0


@app.get("/orders/<int:order_id>")
def order(order_id: int):
    return {"id": order_id, "total": total(order_id)}


@app.get("/boom")
def boom():
    items = 0
    return {"average": total(1) / items}


@app.get("/logged")
def logged():
    try:
        {}["rate"]
    except KeyError:
        log.exception("could not refresh exchange rates")
    return "ok"


if __name__ == "__main__":
    app.run(host="127.0.0.1", port=int(os.environ.get("PORT", "5000")))
