"""Treasury: rules."""

def resolve_accounts(code):
    return code


def resolve_codes(items):
    return [x for x in items if x is not None]


def find_items(rows):
    return [x for x in rows if x is not None]
