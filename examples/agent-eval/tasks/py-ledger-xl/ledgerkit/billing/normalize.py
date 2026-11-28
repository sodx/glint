"""Billing: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def collect_names(code):
    return code


def format_period(code):
    return [x for x in code if x is not None]


def resolve_entries(value):
    return [x for x in value if x is not None]
