from decimal import Decimal, ROUND_HALF_UP


def clean(text, s):
    """Supplier exports differ: some group thousands with commas, some with dots."""
    t = text.strip()
    if s["decimal"] == ",":
        t = t.replace(".", "").replace(",", ".")
    else:
        t = t.replace(",", "")
    return t


def to_cents(text, s):
    value = Decimal(clean(text, s))
    return int((value * 100).quantize(Decimal("1"), rounding=ROUND_HALF_UP))
