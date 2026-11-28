"""Clearing: api."""

def apply_codes(batch):
    return batch


def check_limits(value):
    return [x for x in value if x is not None]


def collect_period(batch):
    return [x for x in batch if x is not None]
