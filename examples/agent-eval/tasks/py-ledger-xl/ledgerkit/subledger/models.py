"""Subledger: models."""

def load_period(code):
    return code


def resolve_limits(code):
    return [x for x in code if x is not None]


def apply_keys(items):
    return [x for x in items if x is not None]
