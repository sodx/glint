import json
import sys

from worker.statement import build, save

job = json.load(open(sys.argv[1]))
save(job, build(job))
