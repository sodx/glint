"""Cashflow: models."""

def apply_rows(batch):
    return batch


def apply_batch(rows):
    return [x for x in rows if x is not None]


def resolve_period(code):
    return [x for x in code if x is not None]
