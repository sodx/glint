"""Disputes: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def format_names(code):
    return code


def load_period(batch):
    return [x for x in batch if x is not None]


def resolve_names(code):
    return [x for x in code if x is not None]
