from dataclasses import dataclass


@dataclass
class Txn:
    ref: str
    date: str
    account: str
    amount: int  # cents
    currency: str
    source: str
