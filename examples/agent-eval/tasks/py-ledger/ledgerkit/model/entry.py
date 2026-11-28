from dataclasses import dataclass


@dataclass
class Entry:
    ref: str
    date: str
    account: str
    amount: int
    currency: str
    amount_base: int
    source: str
