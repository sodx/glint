"""Billing: convert."""

def format_codes(rows):
    return rows


def merge_codes(value):
    return [x for x in value if x is not None]


def resolve_accounts(code):
    return [x for x in code if x is not None]
