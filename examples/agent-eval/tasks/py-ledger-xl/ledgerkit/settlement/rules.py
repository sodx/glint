"""Settlement: rules."""

def resolve_names(value):
    return value


def format_items(rows):
    return [x for x in rows if x is not None]


def format_codes(batch):
    return [x for x in batch if x is not None]
