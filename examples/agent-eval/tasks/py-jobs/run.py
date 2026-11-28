"""Monthly statements: one detached worker process per customer, as in production."""
import json
import os
import shutil
import subprocess
import sys
import tempfile

from statements.cycle import next_period

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "out")


def main():
    customers = json.load(open(os.path.join(HERE, "data", "customers.json")))
    shutil.rmtree(OUT, ignore_errors=True)
    os.makedirs(OUT)
    spool = tempfile.mkdtemp(prefix="statements-")
    procs = []
    for c in customers:
        year, month = next_period(c)
        job = {"customer": c["id"], "name": c["name"], "year": year, "month": month, "plan": c["plan"], "out": OUT}
        path = os.path.join(spool, f"{c['id']}.json")
        json.dump(job, open(path, "w"))
        # Workers are detached like the production queue; their output is not kept.
        procs.append(subprocess.Popen([sys.executable, "-m", "worker", path], cwd=HERE,
                                      stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
    for p in procs:
        p.wait()
    shutil.rmtree(spool, ignore_errors=True)
    written = len([f for f in os.listdir(OUT) if f.endswith(".json")])
    print(f"statements: {written} of {len(customers)} written")


if __name__ == "__main__":
    main()
