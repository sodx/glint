"""Nightly billing: normalizes every invoice from data/invoices.json and posts it to the ledger."""
import json
import logging
import os

from billing.process import process

HERE = os.path.dirname(os.path.abspath(__file__))
os.makedirs(os.path.join(HERE, "logs"), exist_ok=True)
logging.basicConfig(filename=os.path.join(HERE, "logs", "billing.log"), level=logging.INFO,
                    format="%(asctime)s %(levelname)s %(name)s %(message)s")
log = logging.getLogger("billing")


def main():
    with open(os.path.join(HERE, "data", "invoices.json")) as f:
        invoices = json.load(f)
    posted, failed = 0, 0
    for raw in invoices:
        try:
            process(raw)
            posted += 1
        except Exception:
            log.exception("invoice %s failed", raw.get("id"))
            failed += 1
    print(f"posted {posted}, failed {failed}")


if __name__ == "__main__":
    main()
