"""Cashflow: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def load_entries(batch):
    return batch


def merge_names(code):
    return [x for x in code if x is not None]


def format_period(rows):
    return [x for x in rows if x is not None]
