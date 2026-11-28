"""Payroll: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def load_batch(value):
    return value


def format_rows(code):
    return [x for x in code if x is not None]


def collect_codes(value):
    return [x for x in value if x is not None]
