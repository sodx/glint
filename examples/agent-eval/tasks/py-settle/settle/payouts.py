import json
import os


def write(result: dict, out_dir: str = "out") -> str:
    os.makedirs(out_dir, exist_ok=True)
    path = os.path.join(out_dir, f"payouts-{result['batch']}.json")
    with open(path, "w") as f:
        json.dump(result, f, indent=1, sort_keys=True)
    return path
