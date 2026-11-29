"""Cron entry: `python3 settle_nightly.py queue/batch-<n>.json` settles one batch and writes out/payouts-<n>.json."""
import datetime
import logging
import os
import sys

from settle import batch, payouts

logging.basicConfig(level=logging.INFO, format="%(message)s")


def note(msg: str) -> None:
    os.makedirs("logs", exist_ok=True)
    with open("logs/settle.log", "a") as f:
        f.write(f"{datetime.datetime.now().strftime('%Y-%m-%dT%H:%M:%S')} {msg}\n")


def main(path: str) -> int:
    name = os.path.basename(path)
    try:
        result = batch.settle(path)
    except Exception as e:
        note(f"{name}: aborted ({type(e).__name__})")
        raise
    out = payouts.write(result)
    note(f"{name}: settled {result['txns']} txns, {len(result['payouts'])} payouts -> {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
