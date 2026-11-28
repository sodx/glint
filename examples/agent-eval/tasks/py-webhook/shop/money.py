from decimal import Decimal

ZERO_DECIMAL = {"JPY", "KRW"}


def from_minor(amount, currency):
    """Provider amounts are integers in the currency's minor unit."""
    currency = currency.upper()
    return str(Decimal(amount) if currency in ZERO_DECIMAL else Decimal(amount) / 100)
