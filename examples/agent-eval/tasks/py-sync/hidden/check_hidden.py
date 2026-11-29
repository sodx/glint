"""Hidden check for py-sync (never copied into a run folder): forces one slow warehouse answer
(3 s, past any sane deadline) and one dropped connection, then requires every order line to be
reserved exactly once. Run with the run folder as the working directory. Prints counts only."""
import collections
import os
import sys
import threading
import time

sys.path.insert(0, os.getcwd())
import run_sync  # noqa: E402
from sync import wms as wms_mod  # noqa: E402

calls = collections.Counter()
lock = threading.Lock()
SLOW, DROP = 7, 15


def network(self):
    with lock:
        calls["n"] += 1
        n = calls["n"]
    if n == DROP:
        raise wms_mod.DroppedConnection("connection reset by peer")
    time.sleep(3.0 if n == SLOW else 0.002)


wms_mod.Warehouse._network = network
seen = []
orig_init = wms_mod.Warehouse.__init__


def init(self, *a, **k):
    orig_init(self, *a, **k)
    seen.append(self)


wms_mod.Warehouse.__init__ = init
try:
    run_sync.main()
except Exception as e:
    print(f"hidden check: forced slow + dropped call ended in {type(e).__name__}")
    sys.exit(1)
lines = list(run_sync.orders.lines(run_sync.orders.open_orders()))
got = collections.Counter((o, s) for o, s, _ in seen[0].reserved())
wrong = sum(1 for o, s, _ in lines if got[(o, s)] != 1)
print(f"hidden check: {len(lines) - wrong} of {len(lines)} order lines reserved exactly once")
sys.exit(1 if wrong else 0)
