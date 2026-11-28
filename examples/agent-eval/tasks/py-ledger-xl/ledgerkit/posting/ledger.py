import json


def write_ledger(entries, path):
    with open(path, "w") as fh:
        json.dump([e.__dict__ for e in entries], fh, indent=1)
