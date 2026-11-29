"""Conversion into the payout currency. Rates are fixed for the batch (published at 22:00 CET)."""
RATES_TO_EUR = {"EUR": 1.0, "GBP": 1.1712, "USD": 0.9234, "SEK": 0.0871, "PLN": 0.2318, "CHF": 1.0646}


def convert(amount: int, src: str, dst: str) -> int:
    if src == dst:
        return amount
    return round(amount * RATES_TO_EUR[src] / RATES_TO_EUR[dst])
