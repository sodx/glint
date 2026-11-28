"""Exports: rules."""

def build_accounts(value):
    return value


def build_period(batch):
    return [x for x in batch if x is not None]


def format_accounts(value):
    return [x for x in value if x is not None]
