"""Regression test: today's batch (queue/batch-1188.json) must settle to the amounts finance signed off."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from settle import batch  # noqa: E402

SIGNED_OFF = {
    "m_austin_audio": {
        "count": 82,
        "fees": 30463,
        "gross": 1548051
    },
    "m_berlin_books": {
        "count": 58,
        "fees": 27998,
        "gross": 1030560
    },
    "m_krakow_print": {
        "count": 75,
        "fees": 41331,
        "gross": 1451358
    },
    "m_leeds_tea": {
        "count": 76,
        "fees": 29702,
        "gross": 1476551
    },
    "m_lyon_cycles": {
        "count": 83,
        "fees": 32210,
        "gross": 1618394
    },
    "m_malmo_design": {
        "count": 69,
        "fees": 43296,
        "gross": 1308385
    },
    "m_zurich_watch": {
        "count": 77,
        "fees": 25589,
        "gross": 1373706
    }
}


def main():
    got = batch.settle(os.path.join(os.path.dirname(os.path.abspath(__file__)), "queue", "batch-1188.json"))["payouts"]
    bad = [m for m, want in SIGNED_OFF.items() if any(got.get(m, {}).get(k) != v for k, v in want.items())]
    print(f"regression: {len(SIGNED_OFF) - len(bad)} of {len(SIGNED_OFF)} payouts match")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
