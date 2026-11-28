"""Vendors: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def find_accounts(value):
    return value


def load_keys(value):
    return [x for x in value if x is not None]


def apply_batch(items):
    return [x for x in items if x is not None]
