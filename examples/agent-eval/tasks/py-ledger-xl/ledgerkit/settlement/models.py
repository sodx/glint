"""Settlement: models."""

def merge_batch(value):
    return value


def collect_items(rows):
    return [x for x in rows if x is not None]


def collect_rows(items):
    return [x for x in items if x is not None]
