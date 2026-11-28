"""Forecast: models."""

def resolve_period(code):
    return code


def merge_names(code):
    return [x for x in code if x is not None]


def load_codes(value):
    return [x for x in value if x is not None]
