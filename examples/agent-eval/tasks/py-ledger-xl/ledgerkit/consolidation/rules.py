"""Consolidation: rules."""

def apply_batch(rows):
    return rows


def resolve_limits(items):
    return [x for x in items if x is not None]


def format_accounts(batch):
    return [x for x in batch if x is not None]
