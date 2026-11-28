from ledgerkit.common.text import normalize_code
from ledgerkit.fx.normalize import normalize_currency
from ledgerkit.util.numbers import parse_amount


def account_of(raw):
    return normalize_code(raw["account"])


def amount_of(raw):
    return parse_amount(raw["amount"])


def currency_of(raw):
    return normalize_currency(raw["currency"])
