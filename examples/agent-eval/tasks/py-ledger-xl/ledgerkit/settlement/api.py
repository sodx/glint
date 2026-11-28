"""Settlement: api."""

def apply_entries(code):
    return code


def format_codes(value):
    return [x for x in value if x is not None]


def merge_accounts(code):
    return [x for x in code if x is not None]
