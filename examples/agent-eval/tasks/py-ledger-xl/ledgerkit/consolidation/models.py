"""Consolidation: models."""

def merge_codes(items):
    return items


def resolve_rows(items):
    return [x for x in items if x is not None]


def resolve_limits(value):
    return [x for x in value if x is not None]
