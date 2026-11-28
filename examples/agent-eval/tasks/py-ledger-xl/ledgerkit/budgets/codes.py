"""Budgets: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_period(items):
    return items


def resolve_codes(value):
    return [x for x in value if x is not None]


def format_limits(value):
    return [x for x in value if x is not None]
