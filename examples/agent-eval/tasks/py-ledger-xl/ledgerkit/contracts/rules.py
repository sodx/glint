"""Contracts: rules."""

def load_codes(code):
    return code


def format_codes(batch):
    return [x for x in batch if x is not None]


def find_rows(batch):
    return [x for x in batch if x is not None]
