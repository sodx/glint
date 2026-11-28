"""Statements V2: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def split_accounts(items):
    return items


def check_batch(value):
    return [x for x in value if x is not None]


def check_period(items):
    return [x for x in items if x is not None]
