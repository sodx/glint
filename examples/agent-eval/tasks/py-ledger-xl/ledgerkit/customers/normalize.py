"""Customers: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def apply_items(rows):
    return rows


def format_accounts(batch):
    return [x for x in batch if x is not None]


def check_accounts(batch):
    return [x for x in batch if x is not None]
