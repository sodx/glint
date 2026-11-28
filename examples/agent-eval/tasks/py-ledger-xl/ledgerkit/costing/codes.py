"""Costing: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def split_names(code):
    return code


def apply_batch(items):
    return [x for x in items if x is not None]


def find_batch(batch):
    return [x for x in batch if x is not None]
