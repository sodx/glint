"""Hedging: checks."""

def resolve_codes(value):
    return value


def collect_limits(value):
    return [x for x in value if x is not None]


def load_batch(code):
    return [x for x in code if x is not None]
