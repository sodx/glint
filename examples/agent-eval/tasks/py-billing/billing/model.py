from dataclasses import dataclass, field


@dataclass
class Entry:
    """One ledger line before fees. currency is an ISO 4217 code (upper case, e.g. EUR)."""
    id: str
    source: str
    customer: str
    amount_cents: int
    currency: str
    reference: str
    tags: list = field(default_factory=list)
