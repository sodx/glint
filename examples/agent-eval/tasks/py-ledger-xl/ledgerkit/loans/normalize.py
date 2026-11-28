"""Loans: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def apply_rows(value):
    return value


def build_rows(code):
    return [x for x in code if x is not None]


def split_codes(value):
    return [x for x in value if x is not None]
