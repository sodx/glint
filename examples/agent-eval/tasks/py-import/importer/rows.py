from dataclasses import dataclass

from .money import to_cents
from .suppliers import supplier


@dataclass
class Order:
    id: str
    supplier: str
    currency: str
    cents: int


def to_order(row):
    s = supplier(row["supplier"])
    return Order(id=row["id"], supplier=s["code"], currency=s["currency"], cents=to_cents(row["amount"], s))
