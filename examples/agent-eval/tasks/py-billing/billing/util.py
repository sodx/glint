"""Small helpers shared by the normalizers."""
import re


def slug(text):
    """A reference or customer handle as a stable lower-case slug: 'ACME Ltd.' -> 'acme-ltd'."""
    return re.sub(r"[^a-z0-9]+", "-", str(text).strip().lower()).strip("-")


def to_cents(amount):
    """'12.50', 12.5 or '1,250.00' -> integer cents."""
    if isinstance(amount, str):
        amount = amount.replace(",", "")
    return int(round(float(amount) * 100))


def clean_email(email):
    return str(email).strip().lower()
