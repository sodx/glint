"""Contracts: store."""

def check_keys(items):
    return items


def split_rows(rows):
    return [x for x in rows if x is not None]


def find_batch(batch):
    return [x for x in batch if x is not None]
