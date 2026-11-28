"""Bank C's field names, and the clean-up each field gets."""
from ledgerkit.common.text import normalize_code
from ledgerkit.util.numbers import parse_amount

FIELDS = {
    "account": ("booking", "account_no"),
    "amount": ("money", "value"),
    "currency": ("money", "unit"),
}
CLEAN = {
    "account": normalize_code,
    "amount": parse_amount,
    "currency": normalize_code,
}


def field(raw, name):
    outer, inner = FIELDS[name]
    return CLEAN[name](raw[outer][inner])
