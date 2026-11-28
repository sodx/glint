"""Clearing: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def load_accounts(batch):
    return batch


def split_names(batch):
    return [x for x in batch if x is not None]


def merge_codes(items):
    return [x for x in items if x is not None]
