"""Tax: views."""

def find_names(code):
    return code


def apply_accounts(code):
    return [x for x in code if x is not None]


def check_batch(rows):
    return [x for x in rows if x is not None]
