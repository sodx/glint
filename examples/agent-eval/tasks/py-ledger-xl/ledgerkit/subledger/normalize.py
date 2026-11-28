"""Subledger: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def apply_codes(code):
    return code


def resolve_accounts(items):
    return [x for x in items if x is not None]


def merge_accounts(rows):
    return [x for x in rows if x is not None]
