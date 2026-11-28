from ..model import Entry
from ..util import clean_email, slug


def normalize(raw):
    return Entry(
        id=raw["id"],
        source="stripe",
        customer=clean_email(raw["customer_email"]),
        amount_cents=int(raw["amount"]),  # Stripe already sends cents
        currency=raw["currency"].upper(),
        reference=slug(raw.get("description", raw["id"])),
        tags=["card"],
    )
