"""Consolidation: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_codes(batch):
    return batch


def collect_limits(value):
    return [x for x in value if x is not None]


def format_period(items):
    return [x for x in items if x is not None]
