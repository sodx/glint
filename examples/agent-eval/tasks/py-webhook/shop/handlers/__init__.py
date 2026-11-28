from shop.handlers.payments import payment_succeeded
from shop.handlers.refunds import refund_created

HANDLERS = {
    "payment.succeeded": payment_succeeded,
    "refund.created": refund_created,
}


def dispatch(event):
    handler = HANDLERS.get(event["type"])
    if handler is None:
        return  # not an event we act on
    handler(event["data"]["object"])
