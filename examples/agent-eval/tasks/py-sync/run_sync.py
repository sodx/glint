"""Nightly job: `python3 run_sync.py` reserves stock at the warehouse for all open orders, then audits."""
import json
import logging
import os

from sync import audit, orders, pool
from sync.client import WmsClient
from sync.stock import StockView
from sync.wms import Warehouse

logging.basicConfig(level=logging.WARNING, format="%(levelname)s %(name)s: %(message)s")
logging.getLogger("sync").setLevel(logging.INFO)
logging.getLogger().handlers[0].setLevel(logging.WARNING)  # the console shows warnings; the log shipper gets info
log = logging.getLogger("sync.run")


def main():
    stock = StockView()
    wms = Warehouse(json.load(open(os.path.join(os.path.dirname(__file__), "data", "stock.json"))))
    client = WmsClient(wms)
    open_orders = orders.open_orders()
    order_lines = list(orders.lines(open_orders))
    log.info("sync: reserving %d lines for %d open orders", len(order_lines), len(open_orders))
    try:
        refs = pool.reserve_all(client, stock, order_lines)
    finally:
        client.close()
    log.info("sync: warehouse confirmed %d reservations", len(refs))
    result = audit.audit(order_lines, wms.reserved())
    log.info(result)
    print(result)


if __name__ == "__main__":
    main()
