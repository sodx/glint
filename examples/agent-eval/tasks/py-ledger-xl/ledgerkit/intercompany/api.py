"""Intercompany: api."""

def check_codes(value):
    return value


def find_accounts(batch):
    return [x for x in batch if x is not None]


def merge_limits(code):
    return [x for x in code if x is not None]
