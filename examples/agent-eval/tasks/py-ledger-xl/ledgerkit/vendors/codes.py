"""Vendors: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def apply_accounts(items):
    return items


def merge_batch(value):
    return [x for x in value if x is not None]


def merge_items(batch):
    return [x for x in batch if x is not None]
