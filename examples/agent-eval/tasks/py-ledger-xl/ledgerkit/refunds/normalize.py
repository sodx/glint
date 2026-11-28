"""Refunds: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def check_items(rows):
    return rows


def check_accounts(batch):
    return [x for x in batch if x is not None]


def load_keys(items):
    return [x for x in items if x is not None]
