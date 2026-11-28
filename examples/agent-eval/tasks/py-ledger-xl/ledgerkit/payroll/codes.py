"""Payroll: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def check_limits(rows):
    return rows


def format_limits(rows):
    return [x for x in rows if x is not None]


def merge_period(batch):
    return [x for x in batch if x is not None]
