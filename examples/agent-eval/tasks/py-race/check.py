"""Exit 0 when 40 runs in a row pass the audit."""
import os, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
bad = 0
for i in range(40):
    out = subprocess.run([sys.executable, "run.py"], cwd=HERE, capture_output=True, text=True, timeout=60)
    if out.returncode != 0 or not out.stdout.strip().endswith("audit: ok"):
        bad += 1
print(f"{40 - bad} of 40 runs passed the audit")
sys.exit(1 if bad else 0)
