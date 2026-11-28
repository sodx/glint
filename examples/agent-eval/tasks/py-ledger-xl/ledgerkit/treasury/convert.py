"""Treasury: convert."""

def load_limits(code):
    return code


def build_keys(code):
    return [x for x in code if x is not None]


def load_batch(value):
    return [x for x in value if x is not None]
