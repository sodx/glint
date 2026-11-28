# Data, settings and other inputs

glintd keeps 7 days and at most 100,000 events by default. Every 10 minutes it deletes older events
and the database file shrinks with them. The database also stays under 500 MB (`max_db_bytes`,
`GLINT_MAX_DB_BYTES`, units such as `2GB` work); glintd checks that every 10 seconds and deletes the
oldest events when it is crossed. One event takes at most 1 MB: larger ones (from OpenTelemetry or
agent hooks) are stored with their longest strings cut and marked `meta.truncated`. The Settings view (`,`) changes how long events are kept,
which editor files open in, and whether agents hear about failures. It saves to
`~/.glint/config.toml`, which you can also edit by hand; an environment variable of the same name
wins over both.

Crashes of system tools are not recorded: an exception whose every frame is system code (Homebrew,
`/usr`, `/System`, `/Library`, interpreter installations such as `~/.pyenv/versions` or
`Python.framework`) is a tool crashing on its own, not your program. Turn on **Record crashes of
system tools** in Settings (`system_crashes`, `GLINT_SYSTEM_CRASHES`) to keep them. A script of
yours that fails inside the standard library is always recorded, in your project.

## Projects, problems and runs

A project is a git repository: every linked worktree of a repository is the same project. Events
from a folder outside any repository go to a project named after the folder, listed under
**Elsewhere** at the bottom of the project menu, folded. Throwaway inline code run inside a
repository (a heredoc piped into `python3 -`, `python -c`, `node -e`, `php -r`) is not the
repository's program: it goes to **inline code** under Elsewhere. Failures of folders under
Elsewhere never take the status line unless you are looking at that folder. A web server process that served a folder
and a subfolder of it (a WordPress site and its `wp-admin`) is one project. Projects with only
coding-agent sessions in them are not in the menu: agent sessions live in the Agents view. The menu
lists projects active this week first, then older ones, each with its open problems and last
activity; pin one to keep it on top, hide one you do not want to see, or clear one to delete its
events.

Inside a project, **Problems** groups failures by signature: an exception's class and the line of
your code it came from, else the message with its numbers and quoted values left out and where it
was reported. Twelve identical errors are one problem that says "12 times in 12 runs", with when
it was first and last seen and a button to open the newest. **Runs** lists runs grouped by what
they are: requests, jobs and workers, scripts and tests, browser pages. A coding agent's failed tool
call (a `Bash` command that exited 1) is never a program failure: it does not turn the status line
or the tray red and is not a problem.

Tests fail on purpose more often than you would think: a mock server answers 500, a stub throws
"model loading". When a coding agent runs a test command (`npm test`, `pytest`, `cargo test`,
`php artisan test`, a file under `tests/`) and it exits 0, the failures programs recorded while it
ran, in processes that started during it, are **expected in tests**. They stay out of the status
line, the tray and the Problems list, and the Stop guard leaves them alone. The run they came from
says "expected in tests" instead of an error count and, when opened, names the test command and
lists what failed inside it. A signature no earlier passing test run of the project had is marked
**new**: a test that passes while a request inside it fails may be checking the wrong thing.
Problems lists them folded below the real ones. A test command that fails keeps its failures as
before, and a server that was already running before the tests started keeps its own.

When something does not work, **Save diagnostics report** in Settings (or `glint report`) writes one file
to your Downloads folder with versions, what setup found, its log and glintd's log. Nothing is
sent anywhere; you pass the file on yourself.

<img alt="Glint's Docs view: a page per topic, with an example of every method in PHP, Python, Node, the browser and HTTP" src="assets/docs.png">

The Docs view (`?`) has an example of every method in every language, a page per framework, and
how to add a language of your own.

## OpenTelemetry

glintd takes OpenTelemetry (OTLP over HTTP) on its own port, so programs in Go, Java, .NET, Ruby,
Rust or any language with an OpenTelemetry SDK report requests, SQL, exceptions and error logs with
no Glint code (docs/capture.md, "Any language through OpenTelemetry"). GenAI spans (from
OpenLLMetry, vendor instrumentors, or the GenAI semantic conventions) become LLM calls with the
transcript, tokens and latency:

```bash
OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:23600 OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf python app.py
```

glintd also listens on the standard OTLP port, `127.0.0.1:4318`, unless a collector owns it
(`otlp_addr`, `GLINT_OTLP_ADDR`, `off` to disable).

[Back to the README](../README.md)
