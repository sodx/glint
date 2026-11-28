"""Writes tasks/py-ledger: a ~90-file Python repository where the symptom (a KeyError in currency
conversion, caught and logged to a silenced logger) is three or more files away from its cause
(bank C's field mapping runs currency codes through a helper meant for account codes, which
lowercases them). Names are deliberately close: fx/normalize.py has the right helper, unused by
bank C. Fixing the helper itself breaks account codes, and fixing the lookup leaves lowercase
codes in the ledger; the check rejects both.

    python3 examples/agent-eval/make_py_ledger.py      # rewrites tasks/py-ledger
"""
import csv
import io
import json
import os
import random
import shutil

import sys

HERE = os.path.dirname(os.path.abspath(__file__))
# `--xl`: tasks/py-ledger-xl, the same bug in a repository of 500+ files, with an earlier run's
# failure seeded (round 4).
XL = "--xl" in sys.argv
OUT = os.path.join(HERE, "tasks", "py-ledger-xl" if XL else "py-ledger")

FILES = {}


def f(path, text):
    FILES[path] = text.lstrip("\n")


# ---------------------------------------------------------------- the path that matters
f("run.py", '''
"""Nightly ledger import: reads every bank export in data/, posts it, writes out/ledger.json."""
from ledgerkit.pipeline.run import run_all

if __name__ == "__main__":
    result = run_all("data", "out")
    print(f"posted {result.posted}, rejected {result.rejected}")
''')

f("ledgerkit/__init__.py", "")
f("ledgerkit/pipeline/__init__.py", "")
f("ledgerkit/pipeline/run.py", '''
import os

from ledgerkit.pipeline.stages import Result, collect, publish
from ledgerkit.posting.batch import post_batch


def run_all(data_dir, out_dir):
    txns = collect(data_dir)
    entries, rejected = post_batch(txns)
    publish(entries, os.path.join(out_dir, "ledger.json"))
    return Result(posted=len(entries), rejected=rejected)
''')
f("ledgerkit/pipeline/stages.py", '''
import os
from dataclasses import dataclass

from ledgerkit.posting.ledger import write_ledger
from ledgerkit.sources.registry import reader_for


@dataclass
class Result:
    posted: int
    rejected: int


def collect(data_dir):
    txns = []
    for name in sorted(os.listdir(data_dir)):
        reader = reader_for(name)
        if reader is None:
            continue
        txns.extend(reader(os.path.join(data_dir, name)))
    return txns


def publish(entries, path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    write_ledger(entries, path)
''')
f("ledgerkit/pipeline/schedule.py", '''
import datetime


def nightly_window(now=None):
    now = now or datetime.datetime.now()
    start = now.replace(hour=1, minute=0, second=0, microsecond=0)
    return start, start + datetime.timedelta(hours=3)
''')

f("ledgerkit/sources/__init__.py", "")
f("ledgerkit/sources/registry.py", '''
from ledgerkit.sources.bank_a.rows import read_bank_a
from ledgerkit.sources.bank_b.rows import read_bank_b
from ledgerkit.sources.bank_c.rows import read_bank_c

READERS = {"bank_a": read_bank_a, "bank_b": read_bank_b, "bank_c": read_bank_c}


def reader_for(filename):
    stem = filename.split(".")[0]
    return READERS.get(stem)
''')

for bank, sep, cols in (("a", ",", ("ref", "date", "account", "amount", "currency")),
                        ("b", ";", ("id", "booked", "acct", "value", "ccy"))):
    ref, date, acct, amount, ccy = cols
    f(f"ledgerkit/sources/bank_{bank}/__init__.py", "")
    f(f"ledgerkit/sources/bank_{bank}/rows.py", f'''
import csv

from ledgerkit.model.txn import Txn
from ledgerkit.sources.bank_{bank}.mapping import account_of, amount_of, currency_of


def read_bank_{bank}(path):
    with open(path, newline="") as fh:
        for raw in csv.DictReader(fh, delimiter="{sep}"):
            yield Txn(ref=raw["{ref}"], date=raw["{date}"], account=account_of(raw), amount=amount_of(raw),
                      currency=currency_of(raw), source="bank_{bank}")
''')
    f(f"ledgerkit/sources/bank_{bank}/mapping.py", f'''
from ledgerkit.common.text import normalize_code
from ledgerkit.fx.normalize import normalize_currency
from ledgerkit.util.numbers import parse_amount


def account_of(raw):
    return normalize_code(raw["{acct}"])


def amount_of(raw):
    return parse_amount(raw["{amount}"])


def currency_of(raw):
    return normalize_currency(raw["{ccy}"])
''')
    f(f"ledgerkit/sources/bank_{bank}/parse.py", f'''
"""Header checks for bank {bank.upper()} exports."""
EXPECTED = {list(cols)!r}


def header_ok(header):
    return [h.strip() for h in header] == EXPECTED
''')

f("ledgerkit/sources/bank_c/__init__.py", "")
f("ledgerkit/sources/bank_c/rows.py", '''
import json

from ledgerkit.model.txn import Txn
from ledgerkit.sources.bank_c.mapping import field


def read_bank_c(path):
    """Bank C sends JSON lines with nested amounts."""
    with open(path) as fh:
        for line in fh:
            if not line.strip():
                continue
            raw = json.loads(line)
            yield Txn(ref=raw["txn_id"], date=raw["value_date"][:10], account=field(raw, "account"),
                      amount=field(raw, "amount"), currency=field(raw, "currency"), source="bank_c")
''')
f("ledgerkit/sources/bank_c/mapping.py", '''
"""Bank C's field names, and the clean-up each field gets."""
from ledgerkit.common.text import normalize_code
from ledgerkit.util.numbers import parse_amount

FIELDS = {
    "account": ("booking", "account_no"),
    "amount": ("money", "value"),
    "currency": ("money", "unit"),
}
CLEAN = {
    "account": normalize_code,
    "amount": parse_amount,
    "currency": normalize_code,
}


def field(raw, name):
    outer, inner = FIELDS[name]
    return CLEAN[name](raw[outer][inner])
''')
f("ledgerkit/sources/bank_c/parse.py", '''
"""Bank C value dates come with a time and zone; only the date counts."""


def value_date(s):
    return s[:10]
''')
f("ledgerkit/sources/bank_c/limits.py", '''
MAX_LINE_BYTES = 64_000


def too_long(line):
    return len(line.encode()) > MAX_LINE_BYTES
''')

f("ledgerkit/model/__init__.py", "")
f("ledgerkit/model/txn.py", '''
from dataclasses import dataclass


@dataclass
class Txn:
    ref: str
    date: str
    account: str
    amount: int  # cents
    currency: str
    source: str
''')
f("ledgerkit/model/entry.py", '''
from dataclasses import dataclass


@dataclass
class Entry:
    ref: str
    date: str
    account: str
    amount: int
    currency: str
    amount_base: int
    source: str
''')
f("ledgerkit/model/money.py", '''
def cents(units):
    return int(round(units * 100))


def units(cents):
    return cents / 100
''')

f("ledgerkit/fx/__init__.py", "")
f("ledgerkit/fx/rates.py", '''
"""Rates to EUR, in parts per million, fixed for the night's run."""
RATES = {"EUR": 1_000_000, "USD": 921_000, "GBP": 1_170_000, "CHF": 1_052_000}
BASE = "EUR"
''')
f("ledgerkit/fx/convert.py", '''
from ledgerkit.fx.rates import RATES


def to_base(amount, currency):
    """Cents in `currency` to cents in the base currency."""
    return amount * RATES[currency] // 1_000_000


def from_base(amount, currency):
    return amount * 1_000_000 // RATES[currency]
''')
f("ledgerkit/fx/normalize.py", '''
"""ISO 4217 codes as the rate table spells them."""


def normalize_currency(code):
    return code.strip().upper()
''')
f("ledgerkit/fx/cache.py", '''
_cache = {}


def remember(key, value):
    _cache[key] = value
    return value


def recall(key):
    return _cache.get(key)
''')

f("ledgerkit/posting/__init__.py", "")
f("ledgerkit/posting/batch.py", '''
from ledgerkit.common.logs import get_logger
from ledgerkit.posting.entry import make_entry

log = get_logger("ledgerkit.posting")


def post_batch(txns):
    entries, rejected = [], 0
    for txn in txns:
        try:
            entries.append(make_entry(txn))
        except Exception:
            log.exception("rejected %s from %s", txn.ref, txn.source)
            rejected += 1
    return entries, rejected
''')
f("ledgerkit/posting/entry.py", '''
from ledgerkit.fx.convert import to_base
from ledgerkit.model.entry import Entry
from ledgerkit.posting.rules import check_account


def make_entry(txn):
    check_account(txn.account)
    return Entry(ref=txn.ref, date=txn.date, account=txn.account, amount=txn.amount, currency=txn.currency,
                 amount_base=to_base(txn.amount, txn.currency), source=txn.source)
''')
f("ledgerkit/posting/rules.py", '''
import re

ACCOUNT = re.compile(r"^[a-z]{2}-\\d{4}$")


def check_account(code):
    if not ACCOUNT.match(code):
        raise ValueError(f"bad account code {code!r}")
''')
f("ledgerkit/posting/ledger.py", '''
import json


def write_ledger(entries, path):
    with open(path, "w") as fh:
        json.dump([e.__dict__ for e in entries], fh, indent=1)
''')

f("ledgerkit/common/__init__.py", "")
f("ledgerkit/common/text.py", '''
from ledgerkit.util.strings import clean_code


def normalize_code(value):
    """Codes as the ledger stores them (account numbers, cost centres)."""
    return clean_code(value)


def title(s):
    return " ".join(w.capitalize() for w in s.split())
''')
f("ledgerkit/common/logs.py", '''
import logging


def get_logger(name):
    """Library loggers stay quiet unless the host app configures them (the cron mail was too noisy)."""
    log = logging.getLogger(name)
    log.addHandler(logging.NullHandler())
    log.propagate = False
    return log
''')
f("ledgerkit/common/errors.py", '''
class LedgerError(Exception):
    pass


class SourceError(LedgerError):
    pass
''')

f("ledgerkit/util/__init__.py", "")
f("ledgerkit/util/strings.py", '''
def clean_code(value):
    """Trim and lowercase a code: 'GB-1234 ' -> 'gb-1234'."""
    return value.strip().lower()


def squash(s):
    return " ".join(s.split())
''')
f("ledgerkit/util/numbers.py", '''
def parse_amount(value):
    """'1,234.50' or 1234.5 -> 123450 cents."""
    if isinstance(value, (int, float)):
        return int(round(value * 100))
    return int(round(float(value.replace(",", "")) * 100))
''')

f("ledgerkit/reports/__init__.py", "")
f("ledgerkit/reports/fx_summary.py", '''
from ledgerkit.fx.convert import to_base


def totals_by_currency(rows):
    out = {}
    for row in rows:
        out.setdefault(row["currency"], 0)
        out[row["currency"]] += to_base(row["amount"], row["currency"])
    return out
''')

# ---------------------------------------------------------------- the rest of the repository
random.seed(11)
FILLER = {
    "accounts": ["chart", "lookup", "codes", "groups", "closing", "aliases"],
    "audit": ["trail", "hashes", "export", "retention"],
    "config": ["settings", "loader", "env", "defaults"],
    "importers": ["legacy_csv", "legacy_xml", "sftp", "archive", "dedupe"],
    "notify": ["mail", "slack", "digest"],
    "reports": ["summary", "by_account", "render", "aging", "variance"],
    "reconcile": ["matcher", "tolerance", "suspense", "statements"],
    "util": ["dates", "ids", "paths", "retry", "timing"],
    "common": ["enums", "clock", "registry"],
    "fx": ["history", "sources", "rounding"],
    "posting": ["reversal", "periods", "locks"],
    "cli": ["main", "commands", "output"],
}
VERBS = ["load", "find", "build", "check", "format", "merge", "split", "apply", "resolve", "collect"]
NOUNS = ["rows", "codes", "batch", "period", "entries", "accounts", "names", "limits", "keys", "items"]
for pkg, mods in FILLER.items():
    if f"ledgerkit/{pkg}/__init__.py" not in FILES:
        f(f"ledgerkit/{pkg}/__init__.py", "")
    for mod in mods:
        path = f"ledgerkit/{pkg}/{mod}.py"
        if path in FILES:
            continue
        fns = random.sample([f"{v}_{n}" for v in VERBS for n in NOUNS], 3)
        body = [f'"""{pkg.title()}: {mod.replace("_", " ")}."""', ""]
        for i, fn in enumerate(fns):
            arg = random.choice(["items", "value", "rows", "code", "batch"])
            if i == 1:
                body += [f"def {fn}({arg}):", f"    return [{fns[0]}(x) for x in {arg}]", "", ""]
            elif i == 2:
                body += [f"def {fn}({arg}, limit=100):", f"    seen = []", f"    for x in {arg}:",
                         f"        if len(seen) >= limit:", f"            break", f"        seen.append(x)", f"    return seen", "", ""]
            else:
                body += [f"def {fn}({arg}):", f"    if {arg} is None:", f"        return None", f"    return {arg}", "", ""]
        f(path, "\n".join(body).rstrip() + "\n")


if XL:
    # Forty more packages of ten modules each, named like the rest of a ledger system.
    AREAS = ["billing", "budgets", "cashflow", "clearing", "collections", "consolidation", "contracts", "costing", "credit",
             "customers", "deposits", "disputes", "dunning", "exports", "fees", "forecast", "grants", "hedging", "imports_v2",
             "intercompany", "interest", "invoicing", "journals", "leases", "loans", "margins", "netting", "payables", "payroll",
             "pricing", "provisions", "receivables", "refunds", "settlement", "statements_v2", "subledger", "tax", "treasury",
             "vendors", "writeoffs"]
    MODS = ["api", "models", "rules", "normalize", "convert", "codes", "service", "store", "views", "checks"]
    for area in AREAS:
        f(f"ledgerkit/{area}/__init__.py", "")
        for mod in MODS:
            fns = random.sample([f"{v}_{n}" for v in VERBS for n in NOUNS], 3)
            body = [f'"""{area.replace("_", " ").title()}: {mod}."""', ""]
            if mod in ("normalize", "codes"):
                # look-alikes of the helpers that matter
                body += ["def normalize_code(value):", "    return value.strip().upper()", "", "",
                         "def clean(value):", "    return value.strip().lower()", "", ""]
            for i, fn in enumerate(fns):
                arg = random.choice(["items", "value", "rows", "code", "batch"])
                body += [f"def {fn}({arg}):", f"    return [x for x in {arg} if x is not None]" if i else f"    return {arg}", "", ""]
            f(f"ledgerkit/{area}/{mod}.py", "\n".join(body).rstrip() + "\n")
    f("ci_last_night.py", '''
"""Last night's import, as CI ran it."""
import subprocess, sys
print(subprocess.run([sys.executable, "run.py"], capture_output=True, text=True).stdout)
''')


# ---------------------------------------------------------------- data and check
def data():
    rnd = random.Random(5)
    accts = [f"{p}-{n:04d}" for p in ("gb", "de", "fr", "ch") for n in (1001, 2002, 3003)]
    ccys = ["EUR", "USD", "GBP", "CHF"]
    a, b, c = io.StringIO(), io.StringIO(), []
    wa = csv.writer(a)
    wa.writerow(["ref", "date", "account", "amount", "currency"])
    wb = csv.writer(b, delimiter=";")
    wb.writerow(["id", "booked", "acct", "value", "ccy"])
    expect = []
    for i in range(300):
        acct, ccy = rnd.choice(accts), rnd.choice(ccys)
        cents = rnd.randint(100, 500_000)
        day = f"2026-11-{rnd.randint(1, 27):02d}"
        if i % 33 == 7:  # 9 rows from bank C
            ref = f"C{i:05d}"
            c.append(json.dumps({"txn_id": ref, "value_date": f"{day}T09:30:00+01:00", "booking": {"account_no": acct.upper() + " "},
                                 "money": {"value": cents / 100, "unit": ccy}}))
            src = "bank_c"
        elif i % 2:
            ref = f"A{i:05d}"
            wa.writerow([ref, day, acct.upper(), f"{cents / 100:.2f}", ccy.lower() if i % 5 == 0 else ccy])
            src = "bank_a"
        else:
            ref = f"B{i:05d}"
            wb.writerow([ref, day, f" {acct}", f"{cents / 100:,.2f}", ccy])
            src = "bank_b"
        expect.append({"ref": ref, "account": acct, "currency": ccy, "amount": cents, "source": src})
    return a.getvalue(), b.getvalue(), "\n".join(c) + "\n", expect


CHECK = '''
"""Exit 0 when every transaction is posted with the right account, currency and base amount."""
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
RATES = {"EUR": 1_000_000, "USD": 921_000, "GBP": 1_170_000, "CHF": 1_052_000}
out = subprocess.run([sys.executable, "run.py"], cwd=HERE, capture_output=True, text=True, timeout=60)
print(out.stdout.strip() or out.stderr.strip()[-300:])
want = json.loads(%r)
try:
    got = {e["ref"]: e for e in json.load(open(os.path.join(HERE, "out", "ledger.json")))}
except Exception as e:
    print(f"no ledger: {e}")
    sys.exit(1)
missing = wrong = 0
for w in want:
    e = got.get(w["ref"])
    if e is None:
        missing += 1
    elif (e["account"], e["currency"], e["amount"], e["amount_base"]) != (w["account"], w["currency"], w["amount"], w["amount"] * RATES[w["currency"]] // 1_000_000):
        wrong += 1
# Counts only: which rows fail is for the program to tell.
if missing or wrong:
    print(f"{missing} transactions not posted, {wrong} posted with a wrong account, currency or amount")
ok = not missing and not wrong and out.stdout.strip() == f"posted {len(want)}, rejected 0"
sys.exit(0 if ok else 1)
'''


def main():
    if os.path.exists(OUT):
        shutil.rmtree(OUT)
    a, b, c, expect = data()
    FILES["data/bank_a.csv"] = a
    FILES["data/bank_b.csv"] = b
    FILES["data/bank_c.jsonl"] = c
    FILES["check.py"] = CHECK.lstrip() % json.dumps([{k: w[k] for k in ("ref", "account", "currency", "amount", "source")} for w in expect])
    task_xl = {
        "prompt": "Last night's ledger import (`python3 run.py`, run by CI) ended with \"posted 291, rejected 9\". Every transaction "
                  "should be posted. Find out why nine were rejected and fix it, so every transaction is posted correctly. Do not edit "
                  "check.py or the files in data/.",
        "needs": ["python3"],
        "check": ["python3", "check.py"],
        "seed": ["python3", "ci_last_night.py"],
        "seed_remove": ["ci_last_night.py", "out"],
        "hard": True,
        "graph": True,
        "runtime_only": "500+ files with look-alike helpers; rejections logged to a silenced logger; last night's failure seeded",
    }
    FILES["task.json"] = json.dumps(task_xl, indent=2) + "\n" if XL else json.dumps({
        "prompt": "The nightly ledger import `python3 run.py` ends with \"posted 291, rejected 9\". Every transaction should be "
                  "posted. Find out why nine are rejected and fix it, so every transaction is posted correctly. Do not edit "
                  "check.py or the files in data/.",
        "needs": ["python3"],
        "check": ["python3", "check.py"],
        "hard": True,
        "graph": True,
        "runtime_only": "the rejections are logged to a logger that prints nothing; the cause is 4 files from the KeyError",
    }, indent=2) + "\n"
    for path, text in FILES.items():
        p = os.path.join(OUT, path)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w") as fh:
            fh.write(text)
    py = sum(1 for p in FILES if p.endswith(".py"))
    print(f"wrote {len(FILES)} files ({py} Python) to {OUT}")


if __name__ == "__main__":
    main()
