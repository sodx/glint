"""Fees: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def build_names(items):
    return items


def find_items(rows):
    return [x for x in rows if x is not None]


def find_names(rows):
    return [x for x in rows if x is not None]
