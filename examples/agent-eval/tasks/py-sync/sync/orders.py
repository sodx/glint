import json
import os

_PATH = os.path.join(os.path.dirname(__file__), "..", "data", "orders.json")


def open_orders():
    with open(_PATH) as f:
        return [o for o in json.load(f) if o["status"] == "open"]


def lines(orders):
    for o in orders:
        for sku, qty in o["lines"].items():
            yield o["id"], sku, qty
