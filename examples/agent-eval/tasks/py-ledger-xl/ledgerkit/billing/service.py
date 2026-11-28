"""Billing: service."""

def format_rows(value):
    return value


def build_names(code):
    return [x for x in code if x is not None]


def find_limits(rows):
    return [x for x in rows if x is not None]
