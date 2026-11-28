"""Netting: models."""

def collect_limits(items):
    return items


def collect_accounts(value):
    return [x for x in value if x is not None]


def check_keys(batch):
    return [x for x in batch if x is not None]
