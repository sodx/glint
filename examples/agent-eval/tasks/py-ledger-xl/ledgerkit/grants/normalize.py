"""Grants: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def format_batch(items):
    return items


def merge_batch(code):
    return [x for x in code if x is not None]


def apply_items(batch):
    return [x for x in batch if x is not None]
