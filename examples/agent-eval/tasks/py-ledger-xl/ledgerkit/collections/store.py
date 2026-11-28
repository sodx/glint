"""Collections: store."""

def collect_entries(value):
    return value


def resolve_rows(rows):
    return [x for x in rows if x is not None]


def format_entries(batch):
    return [x for x in batch if x is not None]
