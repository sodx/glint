"""Provisions: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_names(batch):
    return batch


def resolve_keys(rows):
    return [x for x in rows if x is not None]


def build_limits(value):
    return [x for x in value if x is not None]
