# Installing Glint on a Mac

Glint shows what your programs did: values, logs, SQL, exceptions, timings and LLM calls from PHP,
Python, Node, the browser and WordPress, in a window on your Mac. Your coding agent (Claude Code,
Cursor and others) reads the same events. Everything stays on your machine.

## In short

1. Drag Glint from the DMG into Applications and open it. The first time, allow it in System
   Settings > Privacy & Security > Open Anyway (step 2 below).
2. Glint asks "Set up this Mac for Glint?". Click **Set up**.
3. Open a new terminal window and start a new session of your coding agent.
4. Check: `glint doctor` shows a check mark on every line, and
   `node -e 'glint({ hello: 1 })'` shows up in the Glint window.

Updates install themselves and bring new parts to what you already set up (new agent hooks, for
example). Until this Mac is set up, the Glint window says so above every section, with a **Set up
this Mac** button.

## What you need

- A Mac with Apple silicon (M1 or newer) and macOS 11 or later. This build does not run on Intel
  Macs.
- For `glint()` in your code: PHP 8.0+, Python 3.9+ or Node 18.19+ (or 20.6+), whichever you use.
  Setup covers the versions your terminal finds (Homebrew, nvm, pyenv and so on); `glint doctor`
  names the other ones it finds and prints the command that covers each. An older PHP or Node is
  left alone, so it keeps working exactly as before.

## Install

1. Open `Glint-<version>-macos-arm64.dmg` and drag Glint into Applications.

2. Open Glint from Applications. The first time, macOS shows a message that it cannot verify the
   app, because this build is not signed and notarized through Apple. Click Done. Then open
   System Settings, go to Privacy & Security, scroll down to the message "Glint was blocked to
   protect your Mac", click Open Anyway and confirm with your password. You do this once.

   If you prefer Terminal, this does the same:

   ```bash
   xattr -dr com.apple.quarantine /Applications/Glint.app
   ```

   If macOS says the app "is damaged and can't be opened", the download was quarantined in the same
   way; the command above fixes it.

3. A small spark appears in the menu bar and the Glint window opens. Allow notifications when
   macOS asks. Glint uses them to tell you when a program fails or waits for you. Click the spark
   to open its menu; **Open Glint** (or ⌥⌘G from anywhere) brings the window back.

4. On the first launch Glint asks whether to set up this Mac, and lists what that changes. Click
   **Set up**. If you clicked **Not now**, the window shows what is set up on this Mac: click **Set
   up this Mac** there (or click the spark and choose **Set up this Mac…**, which opens the same
   list). Once Glint has events, a line above every section says the Mac is not set up until it is;
   **Not now** hides that line for a week. After a few seconds the
   list shows a check mark next to each part that is ready. Open a new terminal window afterwards,
   so your shell picks up the changes. From then on Glint opens at login, with its window closed,
   so the spark is back after a restart; **Open at login** in the spark's menu turns that off. **Show me an example** fills the window with a sample run, so you can
   see what Glint looks like before you send anything yourself.

   The same from Terminal:

   ```bash
   /Applications/Glint.app/Contents/Resources/bin/glint install
   ```

## Try it on one project first

Setup changes your shell profile, PHP and Python settings and your coding agents' settings in one
go. To try Glint on a single project before that, open the app (it starts glintd) and skip step 4.
The `glint` command inside the app carries its own copy of the PHP, Python and Node SDKs, so it
can give Glint to one command, or to one terminal window, and to nothing else:

```bash
alias glint=/Applications/Glint.app/Contents/Resources/bin/glint
glint run -- npm test
glint run --timeout 20 -- npm start
```

`glint run` runs the command with `glint()` and uncaught-error capture in PHP, Python and Node,
stops it at the time limit (60 seconds unless you pass `--timeout`, 0 for none), and prints what
failed. An Electron app runs with its windows hidden. For a whole terminal session instead:

```bash
eval "$(glint env)"          # zsh and bash; fish: glint env | source
```

Both set only `NODE_OPTIONS`, `PYTHONPATH`, `PHP_INI_SCAN_DIR`, `GLINT_URL` and `GLINT_PROJECT` for
that command or shell. They point at a copy of the SDKs that `glint` unpacks into
`~/Library/Caches/glint/`, one folder per version. Nothing else on the Mac changes, and closing the
terminal undoes it. When you like it, run setup as in step 4.

## Check it

```bash
glint doctor
```

`glint doctor` says whether Glint is running and answering, whether the login service runs it,
whether Glint.app opens at login, whether `glint()` works in PHP, Python and Node, which other PHP and Python versions (Homebrew
versions, pyenv versions, a virtual environment) do not have `glint()` yet and how to add it, and
which coding agents know about Glint. Then send something:

```bash
echo '<?php glint(["hello" => "from PHP"]);' > /tmp/hi.php && php /tmp/hi.php
python3 -c 'glint({"hello": "from Python"})'
node -e 'glint({ hello: "from Node" })'
```

Each value shows up in the Glint window. Press `?` there for the full documentation, with an
example of every method in every language, and `,` for Settings.

Code that runs in Docker, a dev container or on a machine you reach over SSH needs one more step:
run `glint docker` in the project folder and add what it prints to your compose file (see
"Docker and remote machines" in the README).

After an update Glint refreshes what setup installed: the SDKs that PHP, Python and Node load,
and the hooks of each coding agent that already has Glint. An agent you never connected, or one you
installed after setup, stays as it is until you click **Set up this Mac** again.

Glint updates itself: when a new version is out, the spark's menu shows **Update to x.y.z…** and
the window shows a banner with **Update and restart**; one click installs it, glintd and the `glint` command included, and
restarts Glint. The version you have is in the window title, in About Glint and at the bottom of
the window's ⋯ menu, where **Check for updates** looks right away and answers in the menu: "Up to
date", **Update to x.y.z and restart**, or why it could not check. Glint opened in a browser tab
shows the version there and links to the releases page instead.

## What setup changes on your Mac

Setup writes these files, lists each one in `~/.glint/installed.json`, and `glint uninstall`
removes them again, even if the PHP or Python they belong to is no longer on your PATH:

- `~/Library/LaunchAgents/local.glint.glintd.plist`, so the Glint service starts when you log in.
  If glintd stops with an error, macOS starts it again after 10 seconds; it never restarts in a
  tight loop. A Glint service that finds another glintd on its port waits for that one to stop.
- `~/Library/LaunchAgents/local.glint.app.login.plist`, so Glint.app opens at login with its
  window closed (it shows in System Settings > General > Login Items as Glint). Turning off
  **Open at login** in the spark's menu removes it, and setting up again leaves it off.
- `~/.glint/` with the service, the command line tool, the SDKs, the settings and the event
  database. If the database file is damaged, glintd moves it aside as `glint.db.corrupt-<time>`
  and starts with an empty one.
- a `99-glint.ini` and a small `glint-prepend.php` in PHP's configuration folder, so every PHP
  script has `glint()`. The small file loads Glint only while `~/.glint` is there and the PHP is
  8.0 or newer, so deleting `~/.glint` never breaks PHP.
- a `glint.pth` in Python's user site-packages, so every Python program has `glint()`.
- a few marked lines in your shell profile (`~/.zshrc`, or `$ZDOTDIR/.zshrc` when you set
  ZDOTDIR), so Node has `glint()` and the `glint` command is on your PATH. Node gets `glint()`
  only while `~/.glint` is there.
- the MCP server entry for the coding agents it finds (Claude Code, Cursor, VS Code, Windsurf,
  Gemini CLI, Codex), and hooks in `~/.claude/settings.json` for Claude Code. Before each change
  a file gets a timestamped `.glint-backup-<time>` copy (the newest five are kept).

Glint never sends anything off your Mac. SDKs send nothing when `APP_ENV` or `NODE_ENV` is
`production`, so a production deployment stays untouched even with the same code. WordPress sites
report only when they are development sites: `WP_ENVIRONMENT_TYPE` is `local` or `development`,
or `WP_DEBUG` is on.

When glintd is running but stuck, your programs do not wait for it: PHP gives up after half a
second and tells the next PHP processes (php-fpm's next requests) to skip Glint for 5 seconds,
and a Node program never waits more than a quarter of a second at exit.

## Uninstall

Click the spark and choose **Uninstall Glint…**. After you confirm, Glint removes what setup
added, stops recording and quits. Then move the app to the Trash, and delete `~/.glint` if you
also want the stored events and settings gone.

From Terminal, quit Glint first (click the spark, then **Quit Glint**), then run:

```bash
glint uninstall
```

A Glint that is still running quits by itself when it sees the uninstall, instead of starting the
service again. Either way, uninstall removes the `99-glint.ini` of every PHP on the Mac (Homebrew
versions, Herd, the system's), not only the one on your PATH.

Quit stops recording only when there is no login service (before setup, or after uninstall): then
the glintd that Glint started stops with it. After setup, glintd keeps recording while the window
is closed and after Quit.

## When something is off

| What you see | What to do |
|---|---|
| macOS won't open the app | Follow step 2: Privacy & Security, Open Anyway, or the `xattr` command. |
| No spark in the menu bar | On a MacBook with a notch, menu bar icons can hide behind it. Quit an app with a long menu, or look for the Glint icon in the Dock instead: it shows a badge on failures. After a restart, Glint opens by itself only once this Mac is set up and **Open at login** is on. |
| No notifications | System Settings > Notifications > Glint, and allow them. |
| `glint()` is undefined | Open a new terminal window. Run `glint doctor`, which says what is missing. Code run with `php -r` never gets it (PHP applies the prepend only to script files): run it as `glint run -- php -r '…'`, which loads the SDK first, or use a PHP file. |
| A server or worker sends nothing, the terminal does | A program that was already running when you set up Glint keeps running without it: php-fpm and Apache read their settings at start, Python reads them when it starts, Node reads NODE_OPTIONS from the terminal it was started in, and the pm2 daemon keeps its old environment. `glint doctor`, the Glint window and your coding agent name each one (php-fpm, Apache, gunicorn, uwsgi, Celery and RQ workers, a Jupyter kernel, Laravel queue workers and Octane, Symfony Messenger, `next dev`, vite, nodemon, pm2) with the command that restarts it, such as `valet restart`, `brew services restart php@8.2` or `pm2 update`. Glint never restarts them itself. |
| A page fails with `Call to undefined function glint()` | Glint is not loaded in that PHP (see the two rows above). In code that may run where Glint is not set up, write `function_exists('glint') && glint($x);`. |
| `glint()` is undefined in one PHP or Python version, or in a virtual environment | Run `glint doctor`. Its coverage line names each one and the command that adds `glint()` there. |
| glint() stopped working in Python or PHP after `brew upgrade` | Each Python version has its own user site-packages and each PHP its own ini folder, so a new version starts without Glint. glintd notices within a minute of starting and then every 12 hours and sets the new version up again, only for languages you set up before. To do it now, run `glint repair`. |
| Node tools start slower or Ctrl-C acts differently | Glint loads nothing into package managers, compilers, linters and coding agents (npm, npx, yarn, pnpm, corepack, tsc, tsserver, eslint, prettier, biome, node-gyp, Claude Code). Other Node programs get signal handlers only after they first send something, and Ctrl-C then waits at most 300 ms. Name another tool to skip in `GLINT_NODE_SKIP` (comma separated script names, such as `GLINT_NODE_SKIP=webpack,turbo`). |
| Node says `--import` is not allowed or unknown | That Node is older than 18.19. Setup leaves NODE_OPTIONS alone for it; if you switched Node versions afterwards, update Node or remove the glint lines from your shell profile. |
| The menu says "Not recording" | Open Glint: the window says why and can start it again. Glint starts its own copy when the login service does not answer; the reason is in `~/.glint/glintd.log` and in the diagnostics report. |
| `glint: command not found` | Open a new terminal window, or run `/Applications/Glint.app/Contents/Resources/bin/glint`. |
| The window says "This Mac is not set up" | Click **Set up this Mac** in that line. It names what is missing; Settings > This Mac shows each part and why. |
| Claude Code says it has no Glint server | Glint was not set up yet, or the session started before setup. Click **Set up this Mac** in the Glint window, then start a new Claude Code session. An agent you install later gets Glint the next time you click it. |
| Setup reported a problem | Read `~/.glint/setup.log`. PHP's configuration folder may need `sudo` on some setups; run the install command from step 4 in Terminal to see the details. |

## Sending diagnostics

To report a bug, choose **Report a problem** in the window's ⋯ menu. Glint saves the
diagnostics report described below to Downloads and opens a new issue on GitHub with the version
filled in. Read the report, drag it into the issue and submit it yourself; Glint sends nothing.

When something still does not work, click the spark and choose **Save diagnostics report…**. It
works even when Glint is not recording. The same report is in the Glint window (Settings > This
Mac, or the first-run card when a step failed), and `glint report` writes it from Terminal. Glint writes
one text file to your Downloads folder and shows it in Finder. Nothing is sent anywhere: send the
file yourself to whoever helps you.

The file has the versions of the app, glintd, the `glint` tool and macOS, what `glint doctor`
finds (opening at login included), the last `~/.glint/setup.log`, the end of glintd's log, `~/.glint/config.toml` with
secrets removed, whether Glint.app still carries the download quarantine flag, your login
shell and its PATH, and the coding agents Glint found.
