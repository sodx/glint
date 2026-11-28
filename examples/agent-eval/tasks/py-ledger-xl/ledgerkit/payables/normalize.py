"""Payables: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def resolve_accounts(code):
    return code


def build_period(code):
    return [x for x in code if x is not None]


def resolve_batch(batch):
    return [x for x in batch if x is not None]
