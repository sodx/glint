"""Collections: models."""

def find_items(rows):
    return rows


def build_items(rows):
    return [x for x in rows if x is not None]


def load_codes(rows):
    return [x for x in rows if x is not None]
