"""Invoicing: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def build_codes(value):
    return value


def check_names(value):
    return [x for x in value if x is not None]


def collect_names(value):
    return [x for x in value if x is not None]
