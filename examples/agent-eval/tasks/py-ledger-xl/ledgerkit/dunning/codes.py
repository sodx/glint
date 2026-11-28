"""Dunning: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def format_keys(batch):
    return batch


def find_codes(items):
    return [x for x in items if x is not None]


def merge_items(batch):
    return [x for x in batch if x is not None]
