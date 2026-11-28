"""Nightly ledger import: reads every bank export in data/, posts it, writes out/ledger.json."""
from ledgerkit.pipeline.run import run_all

if __name__ == "__main__":
    result = run_all("data", "out")
    print(f"posted {result.posted}, rejected {result.rejected}")
