"""Contracts: api."""

def build_accounts(code):
    return code


def build_period(rows):
    return [x for x in rows if x is not None]


def merge_batch(rows):
    return [x for x in rows if x is not None]
