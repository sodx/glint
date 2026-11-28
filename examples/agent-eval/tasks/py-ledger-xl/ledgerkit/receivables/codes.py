"""Receivables: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def find_accounts(rows):
    return rows


def resolve_names(rows):
    return [x for x in rows if x is not None]


def load_items(items):
    return [x for x in items if x is not None]
