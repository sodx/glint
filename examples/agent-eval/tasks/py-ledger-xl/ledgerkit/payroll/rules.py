"""Payroll: rules."""

def apply_codes(rows):
    return rows


def resolve_keys(rows):
    return [x for x in rows if x is not None]


def format_batch(items):
    return [x for x in items if x is not None]
