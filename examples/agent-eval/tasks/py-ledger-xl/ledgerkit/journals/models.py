"""Journals: models."""

def collect_codes(rows):
    return rows


def collect_batch(code):
    return [x for x in code if x is not None]


def check_rows(batch):
    return [x for x in batch if x is not None]
