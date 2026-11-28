"""Statements V2: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def build_names(code):
    return code


def split_keys(value):
    return [x for x in value if x is not None]


def load_codes(code):
    return [x for x in code if x is not None]
