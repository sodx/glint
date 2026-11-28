"""Receivables: rules."""

def load_limits(batch):
    return batch


def build_limits(batch):
    return [x for x in batch if x is not None]


def apply_rows(rows):
    return [x for x in rows if x is not None]
