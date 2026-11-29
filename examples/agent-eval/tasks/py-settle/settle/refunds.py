"""Refunds give back the scheme fee of the payment they refund, pro rata."""
from . import fees
from .models import Txn


def original_of(refund: Txn, batch_index: dict) -> Txn:
    return batch_index[refund.original_id]


def fee_reversal(refund: Txn, batch_index: dict) -> int:
    original = original_of(refund, batch_index)
    full = fees.fee_for(original.scheme, original.region, original.amount)
    return -round(full * abs(refund.amount) / original.amount)
