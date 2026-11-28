"""Customers: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def check_codes(value):
    return value


def split_entries(items):
    return [x for x in items if x is not None]


def resolve_period(items):
    return [x for x in items if x is not None]
