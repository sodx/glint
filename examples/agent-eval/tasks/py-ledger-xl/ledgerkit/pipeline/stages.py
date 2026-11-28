import os
from dataclasses import dataclass

from ledgerkit.posting.ledger import write_ledger
from ledgerkit.sources.registry import reader_for


@dataclass
class Result:
    posted: int
    rejected: int


def collect(data_dir):
    txns = []
    for name in sorted(os.listdir(data_dir)):
        reader = reader_for(name)
        if reader is None:
            continue
        txns.extend(reader(os.path.join(data_dir, name)))
    return txns


def publish(entries, path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    write_ledger(entries, path)
