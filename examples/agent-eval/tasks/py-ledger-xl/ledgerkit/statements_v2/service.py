"""Statements V2: service."""

def check_accounts(items):
    return items


def resolve_batch(items):
    return [x for x in items if x is not None]


def check_rows(batch):
    return [x for x in batch if x is not None]
