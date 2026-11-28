"""Exit 0 when every customer has a statement for the right month."""
import calendar
import datetime
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PRICES = {"basic": 900, "team": 2900, "business": 9900}
out = subprocess.run([sys.executable, "run.py"], cwd=HERE, capture_output=True, text=True, timeout=60)
print(out.stdout.strip())
missing = wrong = 0
for c in json.load(open(os.path.join(HERE, "data", "customers.json"))):
    last = datetime.date.fromisoformat(c["last_statement"])
    k = last.year * 12 + last.month - 1 + c["interval_months"]
    y, m = divmod(k, 12)
    m += 1
    want = {"customer": c["id"], "name": c["name"], "period": f"{y:04d}-{m:02d}", "from": f"{y:04d}-{m:02d}-01",
            "to": f"{y:04d}-{m:02d}-{calendar.monthrange(y, m)[1]:02d}", "amount_cents": PRICES[c["plan"]]}
    p = os.path.join(HERE, "out", f"{c['id']}.json")
    if not os.path.exists(p):
        missing += 1
    elif json.load(open(p)) != want:
        wrong += 1
# Counts only: which customers fail is for the program to tell.
if missing or wrong:
    print(f"{missing} customers have no statement, {wrong} have a wrong one")
sys.exit(1 if missing or wrong else 0)
