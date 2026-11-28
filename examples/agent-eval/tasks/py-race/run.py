"""Allocates today's orders against warehouse stock with a worker pool, then audits the result."""
import json
import os
from concurrent.futures import ThreadPoolExecutor

from alloc.audit import audit
from alloc.inventory import Inventory
from alloc.pricing import price_for
from alloc.report import summary

HERE = os.path.dirname(os.path.abspath(__file__))


def allocate(inv, order):
    for line in order["lines"]:
        unit = price_for(line["sku"])
        inv.take(line["sku"], line["qty"], unit)
    return order["id"]


def main():
    orders = json.load(open(os.path.join(HERE, "data", "orders.json")))
    stock = json.load(open(os.path.join(HERE, "data", "stock.json")))
    inv = Inventory(stock)
    with ThreadPoolExecutor(max_workers=8) as pool:
        done = list(pool.map(lambda o: allocate(inv, o), orders))
    problems = audit(stock, inv, orders)
    print(summary(done, problems))


if __name__ == "__main__":
    main()
