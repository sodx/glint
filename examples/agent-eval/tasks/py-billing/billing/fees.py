"""Processing fees per source and currency: (fixed cents, percent)."""

FEES = {
    "EUR": {"stripe": (25, 1.4), "paypal": (35, 2.9), "bank": (0, 0.2)},
    "USD": {"stripe": (30, 2.9), "paypal": (49, 3.49), "bank": (0, 0.5)},
    "GBP": {"stripe": (20, 1.5), "paypal": (30, 2.9), "bank": (0, 0.3)},
}


def fee_for(source, currency, amount_cents):
    fixed, percent = FEES[currency][source]
    return fixed + round(amount_cents * percent / 100)


def apply_fees(entry):
    fee = fee_for(entry.source, entry.currency, entry.amount_cents)
    return entry.amount_cents - fee, fee
