"""Dunning: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_names(code):
    return code


def find_limits(batch):
    return [x for x in batch if x is not None]


def split_period(items):
    return [x for x in items if x is not None]
