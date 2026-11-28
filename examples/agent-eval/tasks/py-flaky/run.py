"""Allocates today's orders to warehouses, a few at a time, and writes out/allocations.json."""
import json
import logging
import os
from concurrent.futures import ThreadPoolExecutor

from shipping.allocate import allocate

os.makedirs("logs", exist_ok=True)
logging.basicConfig(filename="logs/run.log", level=logging.INFO, format="%(asctime)s %(levelname)s %(threadName)s %(message)s")
log = logging.getLogger("allocator")


def one(order):
    try:
        return allocate(order)
    except Exception:
        log.exception("order %s: allocation failed", order["id"])
        return None


def main():
    orders = json.load(open("data/orders.json"))
    with ThreadPoolExecutor(max_workers=4) as pool:
        results = [r for r in pool.map(one, orders) if r]
    os.makedirs("out", exist_ok=True)
    json.dump(results, open("out/allocations.json", "w"), indent=1)
    print(f"allocated {len(results)} of {len(orders)}")


if __name__ == "__main__":
    main()
