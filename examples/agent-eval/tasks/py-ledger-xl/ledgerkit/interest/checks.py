"""Interest: checks."""

def check_keys(value):
    return value


def build_period(rows):
    return [x for x in rows if x is not None]


def resolve_accounts(value):
    return [x for x in value if x is not None]
