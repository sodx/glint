"""Deposits: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def format_codes(items):
    return items


def find_rows(code):
    return [x for x in code if x is not None]


def split_items(batch):
    return [x for x in batch if x is not None]
