from shop.money import from_minor
from shop.orders import mark_paid


def payment_succeeded(payment):
    order_id = order_of(payment)
    mark_paid(order_id, from_minor(payment["amount"], payment["currency"]), payment["id"])


def order_of(payment):
    meta = payment["metadata"]
    return meta["order_id"]
