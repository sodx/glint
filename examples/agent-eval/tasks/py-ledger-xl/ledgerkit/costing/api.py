"""Costing: api."""

def format_items(value):
    return value


def split_accounts(items):
    return [x for x in items if x is not None]


def split_period(code):
    return [x for x in code if x is not None]
