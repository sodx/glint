"""Disputes: api."""

def format_codes(batch):
    return batch


def collect_rows(batch):
    return [x for x in batch if x is not None]


def merge_names(rows):
    return [x for x in rows if x is not None]
