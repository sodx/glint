"""Customers: service."""

def load_codes(code):
    return code


def check_entries(items):
    return [x for x in items if x is not None]


def check_period(batch):
    return [x for x in batch if x is not None]
