import json
import os

STORE = os.environ.get("ORDERS_FILE") or os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "data", "orders.json")


def _load():
    with open(STORE) as f:
        return json.load(f)


def _save(orders):
    with open(STORE, "w") as f:
        json.dump(orders, f, indent=1)


def mark_paid(order_id, amount, payment_id):
    orders = _load()
    o = orders[order_id]
    o.update(status="paid", paid=amount, payment=payment_id)
    _save(orders)


def mark_refunded(order_id, amount):
    orders = _load()
    orders[order_id].update(status="refunded", refunded=amount)
    _save(orders)
