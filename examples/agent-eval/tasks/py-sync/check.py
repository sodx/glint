"""Exit 0 when 40 runs of the nightly sync in a row all end with "audit: ok"."""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
bad = 0
for _ in range(40):
    p = subprocess.run([sys.executable, "run_sync.py"], cwd=HERE, capture_output=True, text=True, timeout=120)
    if p.returncode != 0 or "audit: ok" not in p.stdout:
        bad += 1
print(f"sync: {40 - bad} of 40 runs passed the audit")
sys.exit(1 if bad else 0)
