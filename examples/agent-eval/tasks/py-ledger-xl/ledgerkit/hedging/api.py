"""Hedging: api."""

def apply_batch(value):
    return value


def load_period(items):
    return [x for x in items if x is not None]


def resolve_rows(value):
    return [x for x in value if x is not None]
