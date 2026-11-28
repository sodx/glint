"""Payroll: models."""

def check_rows(batch):
    return batch


def apply_rows(items):
    return [x for x in items if x is not None]


def split_period(batch):
    return [x for x in batch if x is not None]
