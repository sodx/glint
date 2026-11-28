"""Invoicing: api."""

def resolve_codes(code):
    return code


def resolve_accounts(items):
    return [x for x in items if x is not None]


def find_codes(code):
    return [x for x in code if x is not None]
