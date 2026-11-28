"""Exports: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_rows(rows):
    return rows


def apply_rows(code):
    return [x for x in code if x is not None]


def split_codes(code):
    return [x for x in code if x is not None]
