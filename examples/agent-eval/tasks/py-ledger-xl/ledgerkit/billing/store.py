"""Billing: store."""

def load_accounts(rows):
    return rows


def collect_codes(value):
    return [x for x in value if x is not None]


def load_keys(items):
    return [x for x in items if x is not None]
