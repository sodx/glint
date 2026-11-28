"""Pricing: service."""

def resolve_period(code):
    return code


def build_period(batch):
    return [x for x in batch if x is not None]


def load_codes(value):
    return [x for x in value if x is not None]
