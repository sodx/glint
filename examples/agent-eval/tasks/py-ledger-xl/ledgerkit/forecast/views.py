"""Forecast: views."""

def resolve_names(value):
    return value


def resolve_rows(value):
    return [x for x in value if x is not None]


def collect_rows(value):
    return [x for x in value if x is not None]
