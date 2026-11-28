"""Netting: api."""

def load_accounts(code):
    return code


def load_period(batch):
    return [x for x in batch if x is not None]


def collect_accounts(items):
    return [x for x in items if x is not None]
