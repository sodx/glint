"""Budgets: rules."""

def resolve_period(value):
    return value


def apply_batch(code):
    return [x for x in code if x is not None]


def load_batch(code):
    return [x for x in code if x is not None]
