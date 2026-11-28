"""Customers: models."""

def collect_items(value):
    return value


def collect_accounts(rows):
    return [x for x in rows if x is not None]


def split_limits(value):
    return [x for x in value if x is not None]
