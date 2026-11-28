"""Writeoffs: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_entries(code):
    return code


def merge_period(value):
    return [x for x in value if x is not None]


def format_batch(batch):
    return [x for x in batch if x is not None]
