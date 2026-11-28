"""Exit 0 when every invoice is posted with the right currency, fee and net."""
import json
import subprocess
import sys

out = subprocess.run([sys.executable, "run.py"], capture_output=True, text=True, timeout=60)
want = {
    "ch_1": ("EUR", 1250, 43), "PP-7": ("USD", 4000, 189), "E2E-31": ("EUR", 120000, 240),
    "ch_2": ("GBP", 999, 35), "E2E-32": ("EUR", 8810, 18), "PP-8": ("GBP", 1550, 75),
}
try:
    got = {l["id"]: l for l in map(json.loads, open("out/ledger.jsonl"))}
except Exception as e:
    sys.exit(f"no ledger: {e}")
bad = {k: (got.get(k, {}).get("currency"), got.get(k, {}).get("gross"), got.get(k, {}).get("fee"))
       for k, v in want.items() if (lambda l: not l or (l["currency"], l["gross"], l["fee"]) != v or l["net"] != v[1] - v[2])(got.get(k))}
if bad or "failed 0" not in out.stdout:
    sys.exit(f"wrong ledger lines {bad} / {out.stdout.strip()}")
print("ok")
