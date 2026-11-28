"""Grants: convert."""

def resolve_items(batch):
    return batch


def format_rows(batch):
    return [x for x in batch if x is not None]


def check_codes(items):
    return [x for x in items if x is not None]
