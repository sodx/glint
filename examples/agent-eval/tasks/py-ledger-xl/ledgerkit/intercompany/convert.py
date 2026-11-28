"""Intercompany: convert."""

def build_codes(code):
    return code


def build_keys(batch):
    return [x for x in batch if x is not None]


def resolve_period(items):
    return [x for x in items if x is not None]
