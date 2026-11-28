from shop.money import from_minor
from shop.orders import mark_refunded


def refund_created(refund):
    mark_refunded(refund["metadata"]["order_id"], from_minor(refund["amount"], refund["currency"]))
