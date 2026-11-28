from ledgerkit.fx.rates import RATES


def to_base(amount, currency):
    """Cents in `currency` to cents in the base currency."""
    return amount * RATES[currency] // 1_000_000


def from_base(amount, currency):
    return amount * 1_000_000 // RATES[currency]
