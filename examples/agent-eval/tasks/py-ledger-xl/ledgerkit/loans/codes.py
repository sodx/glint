"""Loans: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def split_batch(value):
    return value


def resolve_rows(code):
    return [x for x in code if x is not None]


def resolve_names(value):
    return [x for x in value if x is not None]
