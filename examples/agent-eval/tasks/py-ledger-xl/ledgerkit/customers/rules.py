"""Customers: rules."""

def check_rows(batch):
    return batch


def split_codes(rows):
    return [x for x in rows if x is not None]


def find_entries(batch):
    return [x for x in batch if x is not None]
