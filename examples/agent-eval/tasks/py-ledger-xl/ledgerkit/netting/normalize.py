"""Netting: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_rows(code):
    return code


def check_period(items):
    return [x for x in items if x is not None]


def find_codes(code):
    return [x for x in code if x is not None]
