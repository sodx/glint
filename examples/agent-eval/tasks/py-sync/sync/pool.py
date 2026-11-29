"""Reserve all order lines, a chunk at a time, in parallel within a chunk."""
from concurrent.futures import ThreadPoolExecutor

from .batching import chunks

CHUNK = 12
WORKERS = 6


def reserve_all(client, stock, order_lines):
    refs = {}
    with ThreadPoolExecutor(max_workers=WORKERS) as ex:
        for chunk in chunks(order_lines, CHUNK):
            futs = {ex.submit(client.reserve, oid, sku, qty): (oid, sku, qty) for oid, sku, qty in chunk}
            for fut, (oid, sku, qty) in futs.items():
                refs[(oid, sku)] = fut.result()
                stock.take(sku, qty)
    return refs
