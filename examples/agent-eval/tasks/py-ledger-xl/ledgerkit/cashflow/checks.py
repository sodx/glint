"""Cashflow: checks."""

def resolve_keys(value):
    return value


def find_codes(code):
    return [x for x in code if x is not None]


def collect_limits(batch):
    return [x for x in batch if x is not None]
