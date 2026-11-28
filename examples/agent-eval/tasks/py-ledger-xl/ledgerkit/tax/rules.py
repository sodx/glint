"""Tax: rules."""

def collect_rows(code):
    return code


def merge_period(batch):
    return [x for x in batch if x is not None]


def check_rows(items):
    return [x for x in items if x is not None]
