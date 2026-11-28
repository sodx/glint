"""Statements V2: rules."""

def build_items(value):
    return value


def build_period(items):
    return [x for x in items if x is not None]


def resolve_period(items):
    return [x for x in items if x is not None]
