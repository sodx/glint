"""Provisions: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def merge_accounts(rows):
    return rows


def find_accounts(items):
    return [x for x in items if x is not None]


def find_items(rows):
    return [x for x in rows if x is not None]
