"""Exit 0 when every order is imported with the right amount in cents."""
import hashlib
import json
import os
import subprocess
import sys

out = subprocess.run([sys.executable, "import_orders.py"], capture_output=True, text=True, timeout=60)
if "imported 2000 of 2000" not in out.stdout:
    sys.exit(f"not every order imported: {out.stdout.strip()} {out.stderr.strip()[-300:]}")
try:
    got = [json.loads(l) for l in open("out/orders.jsonl")]
except Exception as e:
    sys.exit(f"no ledger: {e}")
lines = sorted(f"{o['id']}:{o['cents']}" for o in got)
if sum(o["cents"] for o in got) != 498395160:
    sys.exit("the ledger total is wrong: some amounts were parsed wrongly")
if hashlib.sha256("\n".join(lines).encode()).hexdigest() != "d57ed0c93b50c8438c8493c9841940924ebe45bfe0f1c17ae88c920f5aa18e99":
    sys.exit("some orders have the wrong amount")
print("ok")
