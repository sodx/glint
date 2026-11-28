"""Interest: views."""

def resolve_entries(batch):
    return batch


def split_limits(batch):
    return [x for x in batch if x is not None]


def find_entries(value):
    return [x for x in value if x is not None]
