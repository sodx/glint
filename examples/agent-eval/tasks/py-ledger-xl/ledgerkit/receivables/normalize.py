"""Receivables: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def check_accounts(value):
    return value


def build_entries(code):
    return [x for x in code if x is not None]


def check_limits(batch):
    return [x for x in batch if x is not None]
