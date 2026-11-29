<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.png">
    <img alt="Glint" src="docs/assets/banner-light.png" width="100%">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/sodx/glint-releases/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/sodx/glint-releases?label=release&color=a8d62a&labelColor=181a21"></a>
  <img alt="macOS app, Linux CLI" src="https://img.shields.io/badge/macOS%20app-Linux%20CLI-181a21?labelColor=181a21">
  <img alt="MCP" src="https://img.shields.io/badge/MCP-Claude%20Code%20%C2%B7%20Cursor%20%C2%B7%20Codex-181a21?labelColor=181a21">
  <a href="#license"><img alt="License: MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-181a21?labelColor=181a21"></a>
</p>

<p align="center">
  <a href="https://github.com/sodx/glint-releases/releases/latest"><b>Download for Mac</b></a> ·
  <a href="docs/INSTALL.md">Install guide</a> ·
  <a href="#documentation">Docs</a> ·
  <a href="docs/agents.md">Coding agents</a>
</p>

Glint shows what your programs did: values, logs, SQL, exceptions with the values they held,
failing tests, timings and LLM calls from PHP, Python, Node, Electron, React Native and the browser,
live in one window. Your coding agent reads the same events over MCP, so it sees the error, the line
and the values instead of guessing. Everything stays on your machine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/run-dark.png">
  <img alt="A failed checkout in Glint: the request, a call tree with timings, the SQL query, a warning and the exception with its stack" src="docs/assets/run-light.png">
</picture>

## Quick start

Download the [latest release](https://github.com/sodx/glint-releases/releases/latest), drag Glint
into Applications and open it. Glint asks whether to set up this Mac: click **Set up**, then open a
new terminal and start a new session of your coding agent. Send something from any program, with no
import:

```bash
echo '<?php glint(["hello" => "from PHP"]);' > /tmp/hi.php && php /tmp/hi.php
python3 -c 'glint({"hello": "from Python"})'
node -e 'glint({ hello: "from Node" })'
```

To try it on one project without changing your shell or your agents' settings, run a single
command through Glint instead:

```bash
glint run -- npm test
```

Updates install themselves and bring new parts to the agents that already have Glint. Until this
Mac is set up, the window says what is missing above every section, with **Set up this Mac**. To
report a bug, choose **Report a problem** in the window's ⋯ menu.

The [install guide](docs/INSTALL.md) covers the one macOS
prompt you see the first time. On Linux, or to build it yourself, see
[Building from source](docs/from-source.md).

## What you get

```php
glint($order)->label('before save')->orange();                    // any value, as foldable JSON
Glint\Glint::measure('checkout', fn () => $cart->checkout());     // a call tree with timings
```
```python
answer = glint.pause("check the discount before charging")         # waits until you press Continue
```

- `glint()` in every PHP, Python and Node program without an import, and uncaught errors with the
  failing frame's values, with no code at all. [More](docs/capture.md)
- Failing tests from pytest, unittest, jest, vitest, mocha, `node --test`, Playwright Test, Cypress (opt-in) and PHPUnit, with the
  line, expected and actual. Errors your app catches and logs show up marked handled, and
  `glint tail` follows an app's own log file. `glint run` on a test command that passed exits 0
  and calls the failures the tests caused on purpose expected in tests. [More](docs/capture.md)
- When something fails: compare the run with its last good one (values, SQL, HTTP calls, logs,
  timings), replay the request or copy it as curl, copy a regression test in your project's runner,
  or press <kbd>A</kbd> to hand the failure to your coding agent. [More](docs/run-diff.md)
- Findings you didn't ask for: N+1 queries, slow SQL, runs slower than usual and flaky tests, kept
  apart from failures. [More](docs/run-diff.md)
- Glint works out your editor, your test runner and what to show from your projects and this Mac,
  and says why; your own choice always wins. [More](docs/settings.md)
- Laravel, Symfony, Django, Flask, FastAPI, Express, Next.js and WordPress report each request
  with its SQL and exceptions, and Celery, RQ, Laravel queue and Symfony Messenger workers each
  task, with no package or middleware. [More](docs/capture.md#frameworks)
- Go, Java, Kotlin, .NET, Ruby and Rust programs report requests, SQL, exceptions with their stack
  and error logs through OpenTelemetry: point the exporter at glintd, no Glint code.
  [More](docs/capture.md#any-language-through-opentelemetry)
- Electron apps in development report from the main process, renderers and utility processes, and
  `glint run` lets an agent run one hidden and read what failed. [More](docs/capture.md#electron)
- Claude Code, Cursor, VS Code, Windsurf, Gemini CLI and Codex connect over MCP, and Claude Code,
  Codex, Gemini CLI, Cursor and GitHub Copilot hear about a failure right after the command that caused it.
  [More](docs/agents.md)
- Runs become a call tree, `glint.pause()` stops a program until you answer, and `glint expect`
  turns markers into checks. [More](docs/call-tree.md)
- Code in Docker, dev containers or on a server over SSH reports to the same window.
  [More](docs/docker.md)
- React Native and Expo apps in development report errors, failed requests and markers from the
  simulator or the emulator with one line in `metro.config.js`, and from a phone once you turn on
  the phones listener.
  [More](docs/capture.md#react-native-and-expo)
- Passwords, tokens and keys are replaced before anything is stored. [More](docs/secrets.md)

## Works with

**Languages**<br>
<a href="docs/capture.md"><img alt="PHP" src="https://img.shields.io/badge/PHP-181a21?style=flat&logo=php&logoColor=white"></a>
<a href="docs/capture.md"><img alt="Python" src="https://img.shields.io/badge/Python-181a21?style=flat&logo=python&logoColor=white"></a>
<a href="docs/capture.md"><img alt="Node.js" src="https://img.shields.io/badge/Node.js-181a21?style=flat&logo=nodedotjs&logoColor=white"></a>
<a href="docs/capture.md"><img alt="TypeScript" src="https://img.shields.io/badge/TypeScript-181a21?style=flat&logo=typescript&logoColor=white"></a>
<a href="docs/capture.md"><img alt="Browser" src="https://img.shields.io/badge/Browser-181a21?style=flat&logo=googlechrome&logoColor=white"></a>
<a href="docs/capture.md#electron"><img alt="Electron" src="https://img.shields.io/badge/Electron-181a21?style=flat&logo=electron&logoColor=white"></a>
<a href="docs/capture.md#react-native-and-expo"><img alt="React Native" src="https://img.shields.io/badge/React%20Native-181a21?style=flat&logo=react&logoColor=white"></a>

**Through OpenTelemetry**<br>
<a href="docs/capture.md#any-language-through-opentelemetry"><img alt="Go" src="https://img.shields.io/badge/Go-181a21?style=flat&logo=go&logoColor=white"></a>
<a href="docs/capture.md#any-language-through-opentelemetry"><img alt="Java" src="https://img.shields.io/badge/Java-181a21?style=flat&logo=openjdk&logoColor=white"></a>
<a href="docs/capture.md#any-language-through-opentelemetry"><img alt="Kotlin" src="https://img.shields.io/badge/Kotlin-181a21?style=flat&logo=kotlin&logoColor=white"></a>
<a href="docs/capture.md#any-language-through-opentelemetry"><img alt=".NET" src="https://img.shields.io/badge/.NET-181a21?style=flat&logo=dotnet&logoColor=white"></a>
<a href="docs/capture.md#any-language-through-opentelemetry"><img alt="Ruby" src="https://img.shields.io/badge/Ruby-181a21?style=flat&logo=ruby&logoColor=white"></a>
<a href="docs/capture.md#any-language-through-opentelemetry"><img alt="Rust" src="https://img.shields.io/badge/Rust-181a21?style=flat&logo=rust&logoColor=white"></a>

**Frameworks**<br>
<a href="docs/capture.md#frameworks"><img alt="Laravel" src="https://img.shields.io/badge/Laravel-181a21?style=flat&logo=laravel&logoColor=white"></a>
<a href="docs/capture.md#frameworks"><img alt="Symfony" src="https://img.shields.io/badge/Symfony-181a21?style=flat&logo=symfony&logoColor=white"></a>
<a href="docs/capture.md#frameworks"><img alt="WordPress" src="https://img.shields.io/badge/WordPress-181a21?style=flat&logo=wordpress&logoColor=white"></a>
<a href="docs/capture.md#frameworks"><img alt="Django" src="https://img.shields.io/badge/Django-181a21?style=flat&logo=django&logoColor=white"></a>
<a href="docs/capture.md#frameworks"><img alt="Flask" src="https://img.shields.io/badge/Flask-181a21?style=flat&logo=flask&logoColor=white"></a>
<a href="docs/capture.md#frameworks"><img alt="FastAPI" src="https://img.shields.io/badge/FastAPI-181a21?style=flat&logo=fastapi&logoColor=white"></a>
<a href="docs/capture.md#frameworks"><img alt="Celery" src="https://img.shields.io/badge/Celery-181a21?style=flat&logo=celery&logoColor=white"></a>
<a href="docs/capture.md#frameworks"><img alt="RQ" src="https://img.shields.io/badge/RQ-181a21?style=flat"></a>
<a href="docs/capture.md#frameworks"><img alt="Express" src="https://img.shields.io/badge/Express-181a21?style=flat&logo=express&logoColor=white"></a>
<a href="docs/capture.md#frameworks"><img alt="Next.js" src="https://img.shields.io/badge/Next.js-181a21?style=flat&logo=nextdotjs&logoColor=white"></a>
<a href="docs/capture.md#frameworks"><img alt="Vite" src="https://img.shields.io/badge/Vite-181a21?style=flat&logo=vite&logoColor=white"></a>
<a href="docs/capture.md#react-native-and-expo"><img alt="Expo" src="https://img.shields.io/badge/Expo-181a21?style=flat&logo=expo&logoColor=white"></a>

**Test runners**<br>
<a href="docs/capture.md"><img alt="pytest" src="https://img.shields.io/badge/pytest-181a21?style=flat&logo=pytest&logoColor=white"></a>
<a href="docs/capture.md"><img alt="Jest" src="https://img.shields.io/badge/Jest-181a21?style=flat&logo=jest&logoColor=white"></a>
<a href="docs/capture.md"><img alt="Vitest" src="https://img.shields.io/badge/Vitest-181a21?style=flat&logo=vitest&logoColor=white"></a>
<a href="docs/capture.md"><img alt="Mocha" src="https://img.shields.io/badge/Mocha-181a21?style=flat&logo=mocha&logoColor=white"></a>
<a href="docs/capture.md"><img alt="node --test" src="https://img.shields.io/badge/node%20----test-181a21?style=flat&logo=nodedotjs&logoColor=white"></a>
<a href="docs/capture.md"><img alt="PHPUnit" src="https://img.shields.io/badge/PHPUnit-181a21?style=flat&logo=php&logoColor=white"></a>

**Coding agents**<br>
<a href="docs/agents.md"><img alt="Claude Code" src="https://img.shields.io/badge/Claude%20Code-181a21?style=flat&logo=claude&logoColor=white"></a>
<a href="docs/agents.md"><img alt="Cursor" src="https://img.shields.io/badge/Cursor-181a21?style=flat"></a>
<a href="docs/agents.md"><img alt="VS Code" src="https://img.shields.io/badge/VS%20Code-181a21?style=flat"></a>
<a href="docs/agents.md"><img alt="Windsurf" src="https://img.shields.io/badge/Windsurf-181a21?style=flat"></a>
<a href="docs/agents.md"><img alt="Gemini CLI" src="https://img.shields.io/badge/Gemini%20CLI-181a21?style=flat&logo=googlegemini&logoColor=white"></a>
<a href="docs/agents.md"><img alt="Codex" src="https://img.shields.io/badge/Codex-181a21?style=flat&logo=openai&logoColor=white"></a>

The logos are trademarks of their owners and only name what Glint works with.

## Coding agents

<img alt="The Agents view: tool calls by Claude Code, Codex, Cursor and Gemini CLI, and which Glint tools they used" src="docs/assets/agents.png">

Setup registers Glint with the agents it finds, including a Claude Code installed through nvm,
volta, bun or Homebrew that the login shell does not see. When a command fails, Claude Code, Codex, Gemini
CLI and Cursor get the error,
the line and the values with its next step, and when tests pass with new failures inside, it hears
about those too. Agents are told plainly what Glint sees and what it doesn't, and Glint stays quiet
when nothing failed. The Agents view shows which agents used Glint and how fast a failure reached
them. [How it works](docs/agents.md)

### Does it help agents?

On debugging tasks where something already failed, yes. Glint helps most where the evidence is
gone, and it costs nothing when nothing failed: it adds no fixed prompt tokens (cache writes were
the same with and without it).

| With Glint 0.2.5, against no Glint (15 paired runs) | Result |
| --- | --- |
| Time | 24% less in all (322 s against 421 s); faster in 12 of 15 pairs (sign test p = 0.013) |
| Output tokens | 26% fewer (27.5k against 36.9k); fewer in all 15 pairs (p < 0.001) |
| Cached input read | 29% less (7.0M against 9.9M tokens) |
| Tool calls | 19% fewer (79 against 98); not significant |
| Fixed correctly | 15 of 15 (100%) against 12 of 15 (80%) |

The three misses without Glint were all one task: a request that failed once and whose body
nobody logged. Without Glint the agent guessed what the app had sent, three times out of three,
and got it wrong. With Glint it read the value from the failure, three times out of three. When
the cause could be read from the code, Glint only saved time.

How it was tested:
- **Agents:** Claude Code sessions in Claude Desktop, Sonnet and Haiku, each given only the task's
  prompt in a fresh git folder.
- **Tasks:** five debugging tasks where the failure happened before the agent arrived: a batch job
  that died on data that is gone, a request whose body was never logged, a test that fails 2 runs
  in 20, a webhook with a one-line log, and a 545-file repository.
- **Grading:** a hidden check, outside the agent's folder, that passes only for a correct fix.
- **Arms:** both had the same budget (20 tool calls or 8 minutes; no run reached it). The Glint
  arm talked to a sandbox glintd of the 0.2.5 release.
- **Statistics:** pairs of runs on the same task and model, with an exact sign test and a
  Wilcoxon signed-rank test.

These tasks were built so that the evidence lives only in Glint, so they show what Glint does in
that situation, not how often it comes up. Full method, tables and caveats:
[docs/benchmarks/mcp.md](docs/benchmarks/mcp.md), round 5.

## Documentation

| Page | What is in it |
| --- | --- |
| [Install on a Mac](docs/INSTALL.md) | the app, first launch, what setup changes, uninstalling |
| [Building from source](docs/from-source.md) | `glint install` on macOS and Linux, how the global `glint()` gets in |
| [Errors and frameworks](docs/capture.md) | uncaught errors, the browser script, each framework, React Native and WordPress |
| [Coding agents](docs/agents.md) | MCP, hooks for Claude Code, Codex, Gemini CLI, Cursor and GitHub Copilot, the Agents view, connecting by hand |
| [Call tree, pauses and checks](docs/call-tree.md) | `measure`, `pause`, `glint expect` |
| [Docker and remote machines](docs/docker.md) | `glint docker`, dev containers, SSH |
| [Secrets](docs/secrets.md) | what is redacted and how to change it |
| [Data and settings](docs/settings.md) | retention, `config.toml`, diagnostics, OpenTelemetry |
| [Protocol](docs/PROTOCOL.md) · [Architecture](docs/ARCHITECTURE.md) | the wire format, the API and how glintd is built |
| [Working on Glint](docs/development.md) | tests, end-to-end checks, releases |

The window has the same docs built in (press `?`), with an example of every method in every
language.

## License

Glint is licensed under either the [MIT license](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option. Contributions are accepted under the same
terms.
