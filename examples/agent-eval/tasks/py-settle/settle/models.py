from dataclasses import dataclass, field
from typing import Optional


@dataclass
class Txn:
    id: str
    merchant: str
    kind: str              # "payment", "refund" or "chargeback"
    amount: int            # minor units, in `currency`; refunds and chargebacks are negative
    currency: str
    scheme: Optional[str] = None   # card scheme, only on payments
    region: Optional[str] = None   # issuer region, only on payments
    original_id: Optional[str] = None
    captured_at: str = ""


@dataclass
class Line:
    merchant: str
    gross: int = 0         # in the merchant's payout currency
    fees: int = 0
    count: int = 0
    notes: list = field(default_factory=list)

    @property
    def net(self) -> int:
        return self.gross - self.fees
