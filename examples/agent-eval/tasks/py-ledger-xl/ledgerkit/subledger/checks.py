"""Subledger: checks."""

def collect_keys(value):
    return value


def merge_batch(items):
    return [x for x in items if x is not None]


def build_accounts(rows):
    return [x for x in rows if x is not None]
