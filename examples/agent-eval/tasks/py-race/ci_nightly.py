"""Last night's CI: the allocation ran until it had failed a few times."""
import subprocess, sys
fails = 0
for i in range(60):
    out = subprocess.run([sys.executable, "run.py"], capture_output=True, text=True).stdout
    fails += "problem" in out
    if fails >= 3:
        break
print("runs", i + 1, "failing", fails)
