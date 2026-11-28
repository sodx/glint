"""Billing: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def collect_names(code):
    return code


def build_accounts(value):
    return [x for x in value if x is not None]


def build_limits(batch):
    return [x for x in batch if x is not None]
