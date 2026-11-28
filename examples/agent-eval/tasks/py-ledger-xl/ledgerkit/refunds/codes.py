"""Refunds: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def collect_accounts(rows):
    return rows


def find_names(value):
    return [x for x in value if x is not None]


def split_items(value):
    return [x for x in value if x is not None]
