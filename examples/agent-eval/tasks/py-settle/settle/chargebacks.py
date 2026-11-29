"""Chargebacks cost a flat fee and give back nothing; the payment may be from any earlier batch."""
from . import history
from .models import Txn

CHARGEBACK_FEE = 1500  # EUR cents


def original_of(cb: Txn, batch_index: dict) -> Txn:
    if cb.original_id in batch_index:
        return batch_index[cb.original_id]
    return history.find_txn(cb.original_id)


def fee(cb: Txn, batch_index: dict) -> int:
    original_of(cb, batch_index)  # must exist: the scheme rejects chargebacks without one
    return CHARGEBACK_FEE
