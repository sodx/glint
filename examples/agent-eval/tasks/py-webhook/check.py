"""Exit 0 when the webhook records every kind of payment the provider sends."""
import base64, json, os, shutil, sys, tempfile, zlib

HERE = os.path.dirname(os.path.abspath(__file__))
tmp = os.path.join(tempfile.mkdtemp(), "orders.json")
shutil.copy(os.path.join(HERE, "data", "orders.json"), tmp)
os.environ["ORDERS_FILE"] = tmp
sys.path.insert(0, HERE)
from app import handle_webhook  # noqa: E402

# Recorded deliveries from the provider's test mode (compressed so the check stays short).
events = json.loads(zlib.decompress(base64.b64decode(
    "eJylkE0OgjAQha9CukYCimK9ijFNaccEhUJqa0IId7fTGsX/hV1NO/NevzfbgVSSbCICZ8M4iSNi+g7woeN9A8okJysEgASJTckNd82BtOUBhPFl0LvxoOdNaxV2KKXuKqzWoETv/7AaJxow/G6kJWgWPNpZluYLMroTR1Ow8k+w8gFsldP0PdnVmtWVOnotFqwonqlHlNcVjmrYA9rANMOcvEQQ0whOZJVMhAZufvFrCNobfrZefsD/vtjML3Z3AYQmmS4=")))
statuses = [handle_webhook(json.dumps(e).encode()) for e in events]
orders = json.load(open(tmp))
ok = statuses == [200, 200, 200] and orders["o-1043"]["paid"] == "9.99" and orders["o-1042"].get("status") == "paid" \
    and orders["o-1042"].get("paid") == "64.9" and orders["o-1042"].get("payment") == "pay_b" and orders["o-1041"]["status"] == "refunded"
print("webhook ok" if ok else f"webhook answered {statuses}; some orders were not updated")
sys.exit(0 if ok else 1)
