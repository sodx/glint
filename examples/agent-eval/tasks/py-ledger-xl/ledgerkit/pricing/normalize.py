"""Pricing: normalize."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def collect_limits(value):
    return value


def build_names(batch):
    return [x for x in batch if x is not None]


def apply_batch(code):
    return [x for x in code if x is not None]
