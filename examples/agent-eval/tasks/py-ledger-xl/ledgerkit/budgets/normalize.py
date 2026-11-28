"""Budgets: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def build_entries(rows):
    return rows


def load_period(value):
    return [x for x in value if x is not None]


def collect_keys(value):
    return [x for x in value if x is not None]
