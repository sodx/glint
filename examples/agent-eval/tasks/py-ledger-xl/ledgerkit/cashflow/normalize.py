"""Cashflow: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def check_codes(rows):
    return rows


def format_items(batch):
    return [x for x in batch if x is not None]


def find_codes(rows):
    return [x for x in rows if x is not None]
