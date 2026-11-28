"""Journals: service."""

def load_items(batch):
    return batch


def find_entries(batch):
    return [x for x in batch if x is not None]


def build_batch(batch):
    return [x for x in batch if x is not None]
