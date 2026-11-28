from . import ledger
from .sources import NORMALIZERS

_started = False


def validate(entry):
    if entry.amount_cents <= 0:
        raise ValueError(f"{entry.id}: amount must be positive")
    if not entry.customer:
        raise ValueError(f"{entry.id}: no customer")


def process(raw):
    global _started
    if not _started:
        ledger.reset()
        _started = True
    entry = NORMALIZERS[raw["source"]](raw)
    validate(entry)
    return ledger.post(entry)
