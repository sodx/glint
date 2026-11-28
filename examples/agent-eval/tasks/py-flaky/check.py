"""Exit 0 when, whatever Python's hash seed, every order goes to its region's preferred warehouse."""
import json
import os
import subprocess
import sys

want = {"de": "fra-1", "nl": "ams-2", "fr": "par-1", "uk": "lon-1"}
orders = {o["id"]: o for o in json.load(open("data/orders.json"))}
for seed in ["1", "2", "3", "4", "5", "6", "7", "8", "11", "42"]:
    env = dict(os.environ, PYTHONHASHSEED=seed)
    out = subprocess.run([sys.executable, "run.py"], capture_output=True, text=True, timeout=60, env=env)
    if "allocated 12 of 12" not in out.stdout:
        sys.exit(f"seed {seed}: {out.stdout.strip()} {out.stderr.strip()[-200:]}")
    got = json.load(open("out/allocations.json"))
    wrong = [a["order"] for a in got if a["warehouse"] != want[orders[a["order"]]["region"]]]
    if wrong:
        sys.exit(f"seed {seed}: not from the preferred warehouse: {wrong}")
print("ok")
