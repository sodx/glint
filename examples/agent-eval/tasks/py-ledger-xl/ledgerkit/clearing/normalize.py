"""Clearing: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def apply_period(code):
    return code


def split_period(batch):
    return [x for x in batch if x is not None]


def build_accounts(items):
    return [x for x in items if x is not None]
