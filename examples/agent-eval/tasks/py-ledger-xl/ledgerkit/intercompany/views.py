"""Intercompany: views."""

def split_limits(rows):
    return rows


def merge_rows(batch):
    return [x for x in batch if x is not None]


def find_keys(value):
    return [x for x in value if x is not None]
