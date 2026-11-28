"""Intercompany: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def collect_period(batch):
    return batch


def resolve_accounts(code):
    return [x for x in code if x is not None]


def format_limits(batch):
    return [x for x in batch if x is not None]
