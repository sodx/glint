"""Hedging: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def find_keys(rows):
    return rows


def find_accounts(rows):
    return [x for x in rows if x is not None]


def load_rows(value):
    return [x for x in value if x is not None]
