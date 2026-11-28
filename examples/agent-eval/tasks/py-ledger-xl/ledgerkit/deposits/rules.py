"""Deposits: rules."""

def collect_accounts(value):
    return value


def check_period(rows):
    return [x for x in rows if x is not None]


def format_items(value):
    return [x for x in value if x is not None]
