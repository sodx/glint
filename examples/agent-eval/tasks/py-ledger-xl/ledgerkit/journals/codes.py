"""Journals: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def split_period(code):
    return code


def merge_accounts(rows):
    return [x for x in rows if x is not None]


def split_entries(items):
    return [x for x in items if x is not None]
