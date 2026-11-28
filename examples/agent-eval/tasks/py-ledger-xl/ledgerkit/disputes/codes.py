"""Disputes: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def find_items(value):
    return value


def apply_accounts(value):
    return [x for x in value if x is not None]


def apply_batch(items):
    return [x for x in items if x is not None]
