from ..model import Entry
from ..util import clean_email, slug, to_cents


def normalize(raw):
    amount = raw["gross"]
    return Entry(
        id=raw["txn_id"],
        source="paypal",
        customer=clean_email(raw["payer"]["email"]),
        amount_cents=to_cents(amount["value"]),
        currency=amount["currency_code"],
        reference=slug(raw.get("memo") or raw["txn_id"]),
        tags=["wallet"],
    )
