"""Forecast: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def apply_keys(code):
    return code


def find_items(batch):
    return [x for x in batch if x is not None]


def check_limits(rows):
    return [x for x in rows if x is not None]
