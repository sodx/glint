"""Collections: codes."""

def normalize_code(value):
    return value.strip().upper()


def clean(value):
    return value.strip().lower()


def build_rows(batch):
    return batch


def split_keys(value):
    return [x for x in value if x is not None]


def build_names(batch):
    return [x for x in batch if x is not None]
