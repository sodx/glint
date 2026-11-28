"""Last night's import, as CI ran it."""
import subprocess, sys
print(subprocess.run([sys.executable, "run.py"], capture_output=True, text=True).stdout)
