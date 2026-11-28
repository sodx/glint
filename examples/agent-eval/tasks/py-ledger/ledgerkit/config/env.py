"""Config: env."""

def resolve_limits(value):
    if value is None:
        return None
    return value


def load_rows(items):
    return [resolve_limits(x) for x in items]


def build_limits(code, limit=100):
    seen = []
    for x in code:
        if len(seen) >= limit:
            break
        seen.append(x)
    return seen
