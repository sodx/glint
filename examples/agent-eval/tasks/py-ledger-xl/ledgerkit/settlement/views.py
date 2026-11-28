"""Settlement: views."""

def resolve_rows(batch):
    return batch


def merge_limits(items):
    return [x for x in items if x is not None]


def check_names(batch):
    return [x for x in batch if x is not None]
