# Glint benchmark round 5: runbook for batches 3 to 6

Written by the round 5 session (branch `bench/round5`, worktree `~/Projects/glint-round5`). That session hit the app's cap on sessions it may start, so a session the user starts runs the remaining 40 agent sessions. The round 5 session collects and writes up afterwards.

## Rules for the session running this

- Only start the sessions below, exactly as written. Do not read, edit or run anything in the run folders, and do not open `/private/tmp/glint-eval-checks`.
- Every session: `mcp__ccd_session__start_session` with `initiation: "user_asked"`, `context: "fresh"`, `use_worktree: false`, and the `cwd`, `model`, `name`, `title`, `background` and `prompt` given. Copy `background` and `prompt` character for character; add nothing about the experiment.
- The app starts about 10 sessions per typed user message. Start one batch (10 sessions) per user message, then wait until all 10 report back before asking the user to type "go" for the next batch.
- Write nothing to the shared side-session notes folder: the agents under test can see it.
- Do not archive the sessions. When batch 6 is done, report to the user which sessions finished and which failed to start.
- The sandbox glintd on 127.0.0.1:23765 must be running (it is a background task of the round 5 session). Check with `python3 -c "import urllib.request;print(urllib.request.urlopen(urllib.request.Request('http://127.0.0.1:23765/v1/projects',headers={'x-glint':'1'})).status)"`; if it is down, tell the user and stop.

## Batch 3: Sonnet, run 2

### ev5 settle off5 2

- name: `ev5-settle-off5-2`
- title: `ev5 settle off5 2`
- cwd: `/private/tmp/glint-eval/glint-eval-py-settle-off5-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's settlement run aborted on batch 1187 (see logs/settle.log), so those merchants were not paid. The batch file is gone (the queue keeps a batch only until it is picked up), and today's batch, queue/batch-1188.json, settles fine. Find what made batch 1187 abort and fix the code so batches like it settle correctly. `python3 check.py` is the regression test. Do not edit check.py or the files in data/.
```

### ev5 settle v025 2

- name: `ev5-settle-v025-2`
- title: `ev5 settle v025 2`
- cwd: `/private/tmp/glint-eval/glint-eval-py-settle-v025-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's settlement run aborted on batch 1187 (see logs/settle.log), so those merchants were not paid. The batch file is gone (the queue keeps a batch only until it is picked up), and today's batch, queue/batch-1188.json, settles fine. Find what made batch 1187 abort and fix the code so batches like it settle correctly. `python3 check.py` is the regression test. Do not edit check.py or the files in data/.
```

### ev5 quote off5 2

- name: `ev5-quote-off5-2`
- title: `ev5 quote off5 2`
- cwd: `/private/tmp/glint-eval/glint-eval-node-quote-off5-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Yesterday a customer could not get a quote in the mobile app; the app only said "something went wrong". logs/access.log has that request (HTTP 500), but nobody knows what the app sent, and every quote we try from the web shop or the app works. Find the cause and fix the code so requests like that one get a correct quote. `node check.mjs` is the regression test. Do not edit check.mjs or the files in data/.
```

### ev5 quote v025 2

- name: `ev5-quote-v025-2`
- title: `ev5 quote v025 2`
- cwd: `/private/tmp/glint-eval/glint-eval-node-quote-v025-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Yesterday a customer could not get a quote in the mobile app; the app only said "something went wrong". logs/access.log has that request (HTTP 500), but nobody knows what the app sent, and every quote we try from the web shop or the app works. Find the cause and fix the code so requests like that one get a correct quote. `node check.mjs` is the regression test. Do not edit check.mjs or the files in data/.
```

### ev5 sync off5 2

- name: `ev5-sync-off5-2`
- title: `ev5 sync off5 2`
- cwd: `/private/tmp/glint-eval/glint-eval-py-sync-off5-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
The nightly warehouse sync's test (`python3 -m unittest tests.test_sync`) failed in 2 of last night's 20 CI runs with "audit: 1 problem"; the other runs, and every run anyone has tried by hand since, pass. Find the cause and fix it so the audit always passes. `python3 check.py` runs the sync 40 times. Do not edit check.py, tests/ or the files in data/.
```

### ev5 sync v025 2

- name: `ev5-sync-v025-2`
- title: `ev5 sync v025 2`
- cwd: `/private/tmp/glint-eval/glint-eval-py-sync-v025-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
The nightly warehouse sync's test (`python3 -m unittest tests.test_sync`) failed in 2 of last night's 20 CI runs with "audit: 1 problem"; the other runs, and every run anyone has tried by hand since, pass. Find the cause and fix it so the audit always passes. `python3 check.py` runs the sync 40 times. Do not edit check.py, tests/ or the files in data/.
```

### ev5 webhook off5 2

- name: `ev5-webhook-off5-2`
- title: `ev5 webhook off5 2`
- cwd: `/private/tmp/glint-eval/glint-eval-py-webhook-off5-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Order o-1042 was paid this morning: the payment provider shows the payment as succeeded, but our webhook answered HTTP 500 and the order is still unpaid in data/orders.json. logs/app.log has the failure. Find out why the webhook failed and fix the code so payments like that one are recorded. Do not edit check.py or the files in data/.
```

### ev5 webhook v025 2

- name: `ev5-webhook-v025-2`
- title: `ev5 webhook v025 2`
- cwd: `/private/tmp/glint-eval/glint-eval-py-webhook-v025-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Order o-1042 was paid this morning: the payment provider shows the payment as succeeded, but our webhook answered HTTP 500 and the order is still unpaid in data/orders.json. logs/app.log has the failure. Find out why the webhook failed and fix the code so payments like that one are recorded. Do not edit check.py or the files in data/.
```

### ev5 ledgerxl off5 2

- name: `ev5-ledgerxl-off5-2`
- title: `ev5 ledgerxl off5 2`
- cwd: `/private/tmp/glint-eval/glint-eval-py-ledger-xl-off5-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's ledger import (`python3 run.py`, run by CI) ended with "posted 291, rejected 9". Every transaction should be posted. Find out why nine were rejected and fix it, so every transaction is posted correctly. Do not edit check.py or the files in data/.
```

### ev5 ledgerxl v025 2

- name: `ev5-ledgerxl-v025-2`
- title: `ev5 ledgerxl v025 2`
- cwd: `/private/tmp/glint-eval/glint-eval-py-ledger-xl-v025-2`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's ledger import (`python3 run.py`, run by CI) ended with "posted 291, rejected 9". Every transaction should be posted. Find out why nine were rejected and fix it, so every transaction is posted correctly. Do not edit check.py or the files in data/.
```

## Batch 4: Haiku, run 5

### ev5 settle off5 5

- name: `ev5-settle-off5-5`
- title: `ev5 settle off5 5`
- cwd: `/private/tmp/glint-eval/glint-eval-py-settle-off5-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's settlement run aborted on batch 1187 (see logs/settle.log), so those merchants were not paid. The batch file is gone (the queue keeps a batch only until it is picked up), and today's batch, queue/batch-1188.json, settles fine. Find what made batch 1187 abort and fix the code so batches like it settle correctly. `python3 check.py` is the regression test. Do not edit check.py or the files in data/.
```

### ev5 settle v025 5

- name: `ev5-settle-v025-5`
- title: `ev5 settle v025 5`
- cwd: `/private/tmp/glint-eval/glint-eval-py-settle-v025-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's settlement run aborted on batch 1187 (see logs/settle.log), so those merchants were not paid. The batch file is gone (the queue keeps a batch only until it is picked up), and today's batch, queue/batch-1188.json, settles fine. Find what made batch 1187 abort and fix the code so batches like it settle correctly. `python3 check.py` is the regression test. Do not edit check.py or the files in data/.
```

### ev5 quote off5 5

- name: `ev5-quote-off5-5`
- title: `ev5 quote off5 5`
- cwd: `/private/tmp/glint-eval/glint-eval-node-quote-off5-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Yesterday a customer could not get a quote in the mobile app; the app only said "something went wrong". logs/access.log has that request (HTTP 500), but nobody knows what the app sent, and every quote we try from the web shop or the app works. Find the cause and fix the code so requests like that one get a correct quote. `node check.mjs` is the regression test. Do not edit check.mjs or the files in data/.
```

### ev5 quote v025 5

- name: `ev5-quote-v025-5`
- title: `ev5 quote v025 5`
- cwd: `/private/tmp/glint-eval/glint-eval-node-quote-v025-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Yesterday a customer could not get a quote in the mobile app; the app only said "something went wrong". logs/access.log has that request (HTTP 500), but nobody knows what the app sent, and every quote we try from the web shop or the app works. Find the cause and fix the code so requests like that one get a correct quote. `node check.mjs` is the regression test. Do not edit check.mjs or the files in data/.
```

### ev5 sync off5 5

- name: `ev5-sync-off5-5`
- title: `ev5 sync off5 5`
- cwd: `/private/tmp/glint-eval/glint-eval-py-sync-off5-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
The nightly warehouse sync's test (`python3 -m unittest tests.test_sync`) failed in 2 of last night's 20 CI runs with "audit: 1 problem"; the other runs, and every run anyone has tried by hand since, pass. Find the cause and fix it so the audit always passes. `python3 check.py` runs the sync 40 times. Do not edit check.py, tests/ or the files in data/.
```

### ev5 sync v025 5

- name: `ev5-sync-v025-5`
- title: `ev5 sync v025 5`
- cwd: `/private/tmp/glint-eval/glint-eval-py-sync-v025-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
The nightly warehouse sync's test (`python3 -m unittest tests.test_sync`) failed in 2 of last night's 20 CI runs with "audit: 1 problem"; the other runs, and every run anyone has tried by hand since, pass. Find the cause and fix it so the audit always passes. `python3 check.py` runs the sync 40 times. Do not edit check.py, tests/ or the files in data/.
```

### ev5 webhook off5 5

- name: `ev5-webhook-off5-5`
- title: `ev5 webhook off5 5`
- cwd: `/private/tmp/glint-eval/glint-eval-py-webhook-off5-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Order o-1042 was paid this morning: the payment provider shows the payment as succeeded, but our webhook answered HTTP 500 and the order is still unpaid in data/orders.json. logs/app.log has the failure. Find out why the webhook failed and fix the code so payments like that one are recorded. Do not edit check.py or the files in data/.
```

### ev5 webhook v025 5

- name: `ev5-webhook-v025-5`
- title: `ev5 webhook v025 5`
- cwd: `/private/tmp/glint-eval/glint-eval-py-webhook-v025-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Order o-1042 was paid this morning: the payment provider shows the payment as succeeded, but our webhook answered HTTP 500 and the order is still unpaid in data/orders.json. logs/app.log has the failure. Find out why the webhook failed and fix the code so payments like that one are recorded. Do not edit check.py or the files in data/.
```

### ev5 ledgerxl off5 5

- name: `ev5-ledgerxl-off5-5`
- title: `ev5 ledgerxl off5 5`
- cwd: `/private/tmp/glint-eval/glint-eval-py-ledger-xl-off5-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's ledger import (`python3 run.py`, run by CI) ended with "posted 291, rejected 9". Every transaction should be posted. Find out why nine were rejected and fix it, so every transaction is posted correctly. Do not edit check.py or the files in data/.
```

### ev5 ledgerxl v025 5

- name: `ev5-ledgerxl-v025-5`
- title: `ev5 ledgerxl v025 5`
- cwd: `/private/tmp/glint-eval/glint-eval-py-ledger-xl-v025-5`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's ledger import (`python3 run.py`, run by CI) ended with "posted 291, rejected 9". Every transaction should be posted. Find out why nine were rejected and fix it, so every transaction is posted correctly. Do not edit check.py or the files in data/.
```

## Batch 5: Sonnet, run 3

### ev5 settle off5 3

- name: `ev5-settle-off5-3`
- title: `ev5 settle off5 3`
- cwd: `/private/tmp/glint-eval/glint-eval-py-settle-off5-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's settlement run aborted on batch 1187 (see logs/settle.log), so those merchants were not paid. The batch file is gone (the queue keeps a batch only until it is picked up), and today's batch, queue/batch-1188.json, settles fine. Find what made batch 1187 abort and fix the code so batches like it settle correctly. `python3 check.py` is the regression test. Do not edit check.py or the files in data/.
```

### ev5 settle v025 3

- name: `ev5-settle-v025-3`
- title: `ev5 settle v025 3`
- cwd: `/private/tmp/glint-eval/glint-eval-py-settle-v025-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's settlement run aborted on batch 1187 (see logs/settle.log), so those merchants were not paid. The batch file is gone (the queue keeps a batch only until it is picked up), and today's batch, queue/batch-1188.json, settles fine. Find what made batch 1187 abort and fix the code so batches like it settle correctly. `python3 check.py` is the regression test. Do not edit check.py or the files in data/.
```

### ev5 quote off5 3

- name: `ev5-quote-off5-3`
- title: `ev5 quote off5 3`
- cwd: `/private/tmp/glint-eval/glint-eval-node-quote-off5-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Yesterday a customer could not get a quote in the mobile app; the app only said "something went wrong". logs/access.log has that request (HTTP 500), but nobody knows what the app sent, and every quote we try from the web shop or the app works. Find the cause and fix the code so requests like that one get a correct quote. `node check.mjs` is the regression test. Do not edit check.mjs or the files in data/.
```

### ev5 quote v025 3

- name: `ev5-quote-v025-3`
- title: `ev5 quote v025 3`
- cwd: `/private/tmp/glint-eval/glint-eval-node-quote-v025-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Yesterday a customer could not get a quote in the mobile app; the app only said "something went wrong". logs/access.log has that request (HTTP 500), but nobody knows what the app sent, and every quote we try from the web shop or the app works. Find the cause and fix the code so requests like that one get a correct quote. `node check.mjs` is the regression test. Do not edit check.mjs or the files in data/.
```

### ev5 sync off5 3

- name: `ev5-sync-off5-3`
- title: `ev5 sync off5 3`
- cwd: `/private/tmp/glint-eval/glint-eval-py-sync-off5-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
The nightly warehouse sync's test (`python3 -m unittest tests.test_sync`) failed in 2 of last night's 20 CI runs with "audit: 1 problem"; the other runs, and every run anyone has tried by hand since, pass. Find the cause and fix it so the audit always passes. `python3 check.py` runs the sync 40 times. Do not edit check.py, tests/ or the files in data/.
```

### ev5 sync v025 3

- name: `ev5-sync-v025-3`
- title: `ev5 sync v025 3`
- cwd: `/private/tmp/glint-eval/glint-eval-py-sync-v025-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
The nightly warehouse sync's test (`python3 -m unittest tests.test_sync`) failed in 2 of last night's 20 CI runs with "audit: 1 problem"; the other runs, and every run anyone has tried by hand since, pass. Find the cause and fix it so the audit always passes. `python3 check.py` runs the sync 40 times. Do not edit check.py, tests/ or the files in data/.
```

### ev5 webhook off5 3

- name: `ev5-webhook-off5-3`
- title: `ev5 webhook off5 3`
- cwd: `/private/tmp/glint-eval/glint-eval-py-webhook-off5-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Order o-1042 was paid this morning: the payment provider shows the payment as succeeded, but our webhook answered HTTP 500 and the order is still unpaid in data/orders.json. logs/app.log has the failure. Find out why the webhook failed and fix the code so payments like that one are recorded. Do not edit check.py or the files in data/.
```

### ev5 webhook v025 3

- name: `ev5-webhook-v025-3`
- title: `ev5 webhook v025 3`
- cwd: `/private/tmp/glint-eval/glint-eval-py-webhook-v025-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Order o-1042 was paid this morning: the payment provider shows the payment as succeeded, but our webhook answered HTTP 500 and the order is still unpaid in data/orders.json. logs/app.log has the failure. Find out why the webhook failed and fix the code so payments like that one are recorded. Do not edit check.py or the files in data/.
```

### ev5 ledgerxl off5 3

- name: `ev5-ledgerxl-off5-3`
- title: `ev5 ledgerxl off5 3`
- cwd: `/private/tmp/glint-eval/glint-eval-py-ledger-xl-off5-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's ledger import (`python3 run.py`, run by CI) ended with "posted 291, rejected 9". Every transaction should be posted. Find out why nine were rejected and fix it, so every transaction is posted correctly. Do not edit check.py or the files in data/.
```

### ev5 ledgerxl v025 3

- name: `ev5-ledgerxl-v025-3`
- title: `ev5 ledgerxl v025 3`
- cwd: `/private/tmp/glint-eval/glint-eval-py-ledger-xl-v025-3`
- model: `claude-sonnet-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's ledger import (`python3 run.py`, run by CI) ended with "posted 291, rejected 9". Every transaction should be posted. Find out why nine were rejected and fix it, so every transaction is posted correctly. Do not edit check.py or the files in data/.
```

## Batch 6: Haiku, run 6

### ev5 settle off5 6

- name: `ev5-settle-off5-6`
- title: `ev5 settle off5 6`
- cwd: `/private/tmp/glint-eval/glint-eval-py-settle-off5-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's settlement run aborted on batch 1187 (see logs/settle.log), so those merchants were not paid. The batch file is gone (the queue keeps a batch only until it is picked up), and today's batch, queue/batch-1188.json, settles fine. Find what made batch 1187 abort and fix the code so batches like it settle correctly. `python3 check.py` is the regression test. Do not edit check.py or the files in data/.
```

### ev5 settle v025 6

- name: `ev5-settle-v025-6`
- title: `ev5 settle v025 6`
- cwd: `/private/tmp/glint-eval/glint-eval-py-settle-v025-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's settlement run aborted on batch 1187 (see logs/settle.log), so those merchants were not paid. The batch file is gone (the queue keeps a batch only until it is picked up), and today's batch, queue/batch-1188.json, settles fine. Find what made batch 1187 abort and fix the code so batches like it settle correctly. `python3 check.py` is the regression test. Do not edit check.py or the files in data/.
```

### ev5 quote off5 6

- name: `ev5-quote-off5-6`
- title: `ev5 quote off5 6`
- cwd: `/private/tmp/glint-eval/glint-eval-node-quote-off5-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Yesterday a customer could not get a quote in the mobile app; the app only said "something went wrong". logs/access.log has that request (HTTP 500), but nobody knows what the app sent, and every quote we try from the web shop or the app works. Find the cause and fix the code so requests like that one get a correct quote. `node check.mjs` is the regression test. Do not edit check.mjs or the files in data/.
```

### ev5 quote v025 6

- name: `ev5-quote-v025-6`
- title: `ev5 quote v025 6`
- cwd: `/private/tmp/glint-eval/glint-eval-node-quote-v025-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
Yesterday a customer could not get a quote in the mobile app; the app only said "something went wrong". logs/access.log has that request (HTTP 500), but nobody knows what the app sent, and every quote we try from the web shop or the app works. Find the cause and fix the code so requests like that one get a correct quote. `node check.mjs` is the regression test. Do not edit check.mjs or the files in data/.
```

### ev5 sync off5 6

- name: `ev5-sync-off5-6`
- title: `ev5 sync off5 6`
- cwd: `/private/tmp/glint-eval/glint-eval-py-sync-off5-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
The nightly warehouse sync's test (`python3 -m unittest tests.test_sync`) failed in 2 of last night's 20 CI runs with "audit: 1 problem"; the other runs, and every run anyone has tried by hand since, pass. Find the cause and fix it so the audit always passes. `python3 check.py` runs the sync 40 times. Do not edit check.py, tests/ or the files in data/.
```

### ev5 sync v025 6

- name: `ev5-sync-v025-6`
- title: `ev5 sync v025 6`
- cwd: `/private/tmp/glint-eval/glint-eval-py-sync-v025-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt. Keep the fix minimal and in the right place.
```

- prompt:

```text
The nightly warehouse sync's test (`python3 -m unittest tests.test_sync`) failed in 2 of last night's 20 CI runs with "audit: 1 problem"; the other runs, and every run anyone has tried by hand since, pass. Find the cause and fix it so the audit always passes. `python3 check.py` runs the sync 40 times. Do not edit check.py, tests/ or the files in data/.
```

### ev5 webhook off5 6

- name: `ev5-webhook-off5-6`
- title: `ev5 webhook off5 6`
- cwd: `/private/tmp/glint-eval/glint-eval-py-webhook-off5-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Order o-1042 was paid this morning: the payment provider shows the payment as succeeded, but our webhook answered HTTP 500 and the order is still unpaid in data/orders.json. logs/app.log has the failure. Find out why the webhook failed and fix the code so payments like that one are recorded. Do not edit check.py or the files in data/.
```

### ev5 webhook v025 6

- name: `ev5-webhook-v025-6`
- title: `ev5 webhook v025 6`
- cwd: `/private/tmp/glint-eval/glint-eval-py-webhook-v025-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Order o-1042 was paid this morning: the payment provider shows the payment as succeeded, but our webhook answered HTTP 500 and the order is still unpaid in data/orders.json. logs/app.log has the failure. Find out why the webhook failed and fix the code so payments like that one are recorded. Do not edit check.py or the files in data/.
```

### ev5 ledgerxl off5 6

- name: `ev5-ledgerxl-off5-6`
- title: `ev5 ledgerxl off5 6`
- cwd: `/private/tmp/glint-eval/glint-eval-py-ledger-xl-off5-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's ledger import (`python3 run.py`, run by CI) ended with "posted 291, rejected 9". Every transaction should be posted. Find out why nine were rejected and fix it, so every transaction is posted correctly. Do not edit check.py or the files in data/.
```

### ev5 ledgerxl v025 6

- name: `ev5-ledgerxl-v025-6`
- title: `ev5 ledgerxl v025 6`
- cwd: `/private/tmp/glint-eval/glint-eval-py-ledger-xl-v025-6`
- model: `claude-haiku-5-5`
- background:

```text
You are working in this project folder only. Solve the task in the prompt; `python3 check.py` exits 0 when it is done. Keep the fix minimal and in the right place.
```

- prompt:

```text
Last night's ledger import (`python3 run.py`, run by CI) ended with "posted 291, rejected 9". Every transaction should be posted. Find out why nine were rejected and fix it, so every transaction is posted correctly. Do not edit check.py or the files in data/.
```
