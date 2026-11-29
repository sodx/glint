"""Scheme fees: basis points plus a fixed part, by card scheme and issuer region."""
FEES = {
    "visa": {"domestic": (140, 20), "eea": (180, 20), "intl": (290, 25)},
    "mastercard": {"domestic": (150, 20), "eea": (190, 20), "intl": (300, 25)},
    "amex": {"domestic": (260, 0), "eea": (260, 0), "intl": (340, 0)},
}


def fee_for(scheme: str, region: str, amount: int) -> int:
    bps, fixed = FEES[scheme][region]
    return round(abs(amount) * bps / 10000) + fixed
