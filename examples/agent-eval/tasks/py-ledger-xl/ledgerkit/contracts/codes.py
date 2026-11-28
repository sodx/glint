"""Contracts: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def format_batch(rows):
    return rows


def split_keys(code):
    return [x for x in code if x is not None]


def resolve_keys(value):
    return [x for x in value if x is not None]
