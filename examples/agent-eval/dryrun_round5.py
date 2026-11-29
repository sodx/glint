"""Round 5 dry run: every new task, prepared in each arm, must fail its hidden check as seeded and
pass it after the reference fix (applied here, never shipped to a run folder). Needs the v025
sandbox glintd running. Uses run number 99 and removes those folders afterwards.

    python3 examples/agent-eval/dryrun_round5.py
"""
import json
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import desktop  # noqa: E402

FIXES = {
    "py-settle": ("settle/refunds.py", "    return batch_index[refund.original_id]",
                  "    if refund.original_id in batch_index:\n        return batch_index[refund.original_id]\n"
                  "    from . import history\n    return history.find_txn(refund.original_id)"),
    "node-quote": ("src/promos.mjs", "const KINDS = { percent: percentOff, amount: amountOff };",
                   "function bundle(lines, promo) {\n  for (const l of lines) if (l.sku === promo.sku) "
                   "l.discount += Math.floor(l.qty / promo.buy) * (promo.buy - promo.pay) * l.unit;\n}\n\n"
                   "const KINDS = { percent: percentOff, amount: amountOff, bundle };"),
    "py-sync": ("sync/client.py", "            fut = self._ex.submit(self.wms.reserve, order_id, sku, qty)",
                "            fut = self._ex.submit(self.wms.reserve, order_id, sku, qty, idempotency_key=key)"),
}
EXTRA = {"py-sync": ("sync/client.py", "        last = None\n", "        last = None\n        key = self.request_id()\n")}


def hidden(t, work):
    cmd = [a.replace("{hidden}", os.path.join(desktop.CHECKS, t)) for a in desktop.task(t)["hidden_check"]]
    env = dict(os.environ, GLINT_ENABLED="0", GLINT_URL="http://127.0.0.1:9")
    for k in ("PYTHONPATH", "NODE_OPTIONS"):
        env.pop(k, None)
    p = subprocess.run(cmd, cwd=work, env=env, capture_output=True, text=True, timeout=300)
    lines = (p.stdout + p.stderr).strip().splitlines()
    return p.returncode == 0, next((l for l in lines if l.startswith("hidden check")), lines[-1] if lines else "")


def patch(work, f, old, new):
    path = os.path.join(work, f)
    s = open(path).read()
    assert s.count(old) == 1, (f, old)
    open(path, "w").write(s.replace(old, new))


def main():
    ok = True
    for t in FIXES:
        for arm in ("off5", "v025"):
            subprocess.run([sys.executable, os.path.join(HERE, "desktop.py"), "prep", t, arm, "99"], capture_output=True)
            work = os.path.join(desktop.BASE, f"glint-eval-{t}-{arm}-99")
            leaked = [f for f in ("hidden", "incoming", "ci_nightly.py", "mobile_session.mjs") if os.path.exists(os.path.join(work, f))]
            before = hidden(t, work)
            if t in EXTRA:
                patch(work, *EXTRA[t])
            patch(work, *FIXES[t])
            after = hidden(t, work)
            good = not before[0] and after[0] and not leaked
            ok &= good
            print(f"{t:<11}{arm:<5} seeded: {before[1]} | fixed: {after[1]} {'' if not leaked else 'LEAKED ' + str(leaked)} {'OK' if good else 'BAD'}")
            shutil.rmtree(work)
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
