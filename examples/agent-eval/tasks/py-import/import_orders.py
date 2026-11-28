"""Imports data/orders.csv into out/orders.jsonl. Run nightly."""
import csv
import json
import logging
import os

from importer import settings
from importer.rows import to_order
from importer.ledger import Ledger

settings.configure_logging()
log = logging.getLogger("importer")


def main():
    os.makedirs("out", exist_ok=True)
    ledger = Ledger("out/orders.jsonl")
    total = done = 0
    with open("data/orders.csv", newline="", encoding="utf-8") as f:
        for row in csv.DictReader(f):
            total += 1
            try:
                ledger.post(to_order(row))
                done += 1
            except Exception:
                log.exception("order %s could not be imported", row.get("id"))
    ledger.close()
    print(f"imported {done} of {total} orders")


if __name__ == "__main__":
    main()
