"""Last night's CI: 20 runs of the sync test, each with the warehouse simulator's network seeded."""
import os
import subprocess
import sys
import tempfile

SEEDS = [1, 2, 3, 4, 5, 7, 6, 9, 10, 11, 12, 13, 14, 16, 17, 8, 18, 19, 20, 21]  # runs 7 and 16 fail
SITE = '''import importlib.util, os, random, sys
if os.environ.get("CI_SIM_SEED"):
    random.seed(int(os.environ["CI_SIM_SEED"]))
_here = os.path.dirname(os.path.abspath(__file__))
for _p in sys.path:
    _f = os.path.join(_p, "sitecustomize.py")
    if _p and os.path.abspath(_p) != _here and os.path.isfile(_f):
        _s = importlib.util.spec_from_file_location("_site_next", _f)
        _s.loader.exec_module(importlib.util.module_from_spec(_s))
        break
'''
d = tempfile.mkdtemp()
open(os.path.join(d, "sitecustomize.py"), "w").write(SITE)
for i, s in enumerate(SEEDS, 1):
    env = dict(os.environ, CI_SIM_SEED=str(s), PYTHONPATH=os.pathsep.join(filter(None, [d, os.environ.get("PYTHONPATH")])))
    p = subprocess.run([sys.executable, "-m", "unittest", "-q", "tests.test_sync"], env=env, capture_output=True, text=True, timeout=120)
    print(i, p.stderr.strip().splitlines()[-1][-60:])
