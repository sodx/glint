"""Netting: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def split_period(value):
    return value


def collect_rows(value):
    return [x for x in value if x is not None]


def check_accounts(code):
    return [x for x in code if x is not None]
