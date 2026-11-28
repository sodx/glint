# Framework examples

A small app per framework or test runner, with nothing in it about Glint: the global shims hook in
on their own.
`check.py` runs each one against a sandbox glintd and checks what arrives: a run per request with
its summary, SQL with the app line, the exception with its request, logs, and failed outgoing calls.

```bash
python3 examples/frameworks/check.py                  # all whose toolchain is installed
python3 examples/frameworks/check.py laravel express  # some
python3 examples/frameworks/check.py --keep /tmp/fw   # keep the installs and reuse them next time
```

| Folder | Needs | Installs into the work folder |
| --- | --- | --- |
| `laravel/` | php, composer | a fresh `laravel/laravel` app with these files copied over it |
| `django/`, `flask/`, `fastapi/` | python3 | a venv with the framework |
| `express/` | node, npm (PostgreSQL optional, for the pg check) | express, pg |
| `nextjs/` | node, npm | next, react |
| `vite/` | node, npm | vite |
| `pytest/` (also `python -m unittest`) | python3 | a venv with pytest |
| `jest/`, `vitest/`, `mocha/` | node, npm | the runner |
| `nodetest/` | node | nothing |
| `phpunit/` | php 8.1+, composer | PHPUnit, Monolog |

The test runner examples each have tests that fail on purpose. The checks: each failing test
arrives once with its name, file and line, expected and actual; one summary holds the counts; all
of it is in one run; and an error the code catches and logs arrives marked handled.

It needs a glintd binary (`cargo build --release -p glintd`, or `--glintd PATH`), and never
touches your own glintd, `~/.glint` or shell profile.
