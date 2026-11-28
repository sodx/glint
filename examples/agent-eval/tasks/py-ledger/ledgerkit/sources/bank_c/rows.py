import json

from ledgerkit.model.txn import Txn
from ledgerkit.sources.bank_c.mapping import field


def read_bank_c(path):
    """Bank C sends JSON lines with nested amounts."""
    with open(path) as fh:
        for line in fh:
            if not line.strip():
                continue
            raw = json.loads(line)
            yield Txn(ref=raw["txn_id"], date=raw["value_date"][:10], account=field(raw, "account"),
                      amount=field(raw, "amount"), currency=field(raw, "currency"), source="bank_c")
