"""Forecast: api."""

def resolve_limits(code):
    return code


def find_limits(code):
    return [x for x in code if x is not None]


def find_period(items):
    return [x for x in items if x is not None]
