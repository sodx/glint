"""WMS client: every call has a deadline; failed calls are retried."""
import logging
import uuid
from concurrent.futures import ThreadPoolExecutor, TimeoutError as FutureTimeout

log = logging.getLogger("sync.client")

DEADLINE_S = 0.2
RETRIES = 2


class WmsClient:
    def __init__(self, wms):
        self.wms = wms
        self._ex = ThreadPoolExecutor(max_workers=16, thread_name_prefix="wms")

    def reserve(self, order_id, sku, qty):
        last = None
        for attempt in range(RETRIES + 1):
            fut = self._ex.submit(self.wms.reserve, order_id, sku, qty)
            try:
                return fut.result(timeout=DEADLINE_S)
            except FutureTimeout as e:
                last = e
                log.warning("wms reserve %s %s: no answer in %d ms, retrying (%d/%d)", order_id, sku, DEADLINE_S * 1000, attempt + 1, RETRIES)
            except ConnectionError as e:
                last = e
                log.warning("wms reserve %s %s: %s, retrying (%d/%d)", order_id, sku, e, attempt + 1, RETRIES)
        raise RuntimeError(f"wms reserve {order_id} {sku} failed after {RETRIES + 1} attempts") from last

    def request_id(self):
        return uuid.uuid4().hex

    def close(self):
        self._ex.shutdown(wait=True)
