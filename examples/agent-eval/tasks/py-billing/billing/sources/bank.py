from ..model import Entry
from ..util import slug, to_cents


def normalize(raw):
    """A SEPA credit transfer line from the bank export."""
    return Entry(
        id=raw["end_to_end_id"],
        source="bank",
        customer=slug(raw["debtor_name"]),
        amount_cents=to_cents(raw["amount"]),
        currency=slug(raw["ccy"]),
        reference=slug(raw["remittance"]),
        tags=["sepa"],
    )
