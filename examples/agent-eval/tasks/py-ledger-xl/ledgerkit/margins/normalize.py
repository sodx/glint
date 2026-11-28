"""Margins: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def apply_limits(items):
    return items


def check_rows(value):
    return [x for x in value if x is not None]


def split_batch(value):
    return [x for x in value if x is not None]
