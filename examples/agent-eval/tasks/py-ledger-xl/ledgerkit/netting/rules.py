"""Netting: rules."""

def resolve_keys(items):
    return items


def format_accounts(rows):
    return [x for x in rows if x is not None]


def resolve_accounts(value):
    return [x for x in value if x is not None]
