"""Hedging: service."""

def collect_limits(value):
    return value


def apply_period(value):
    return [x for x in value if x is not None]


def format_names(batch):
    return [x for x in batch if x is not None]
