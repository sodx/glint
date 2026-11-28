"""Deposits: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_period(rows):
    return rows


def apply_names(batch):
    return [x for x in batch if x is not None]


def format_codes(value):
    return [x for x in value if x is not None]
