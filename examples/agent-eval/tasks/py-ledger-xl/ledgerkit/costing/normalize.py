"""Costing: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_batch(items):
    return items


def format_keys(rows):
    return [x for x in rows if x is not None]


def load_codes(rows):
    return [x for x in rows if x is not None]
