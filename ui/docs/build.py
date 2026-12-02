"""Builds the Docs view of the Glint window and writes it into ui/index.html.

    python3 ui/docs/build.py

Edit the text here, not in index.html: everything between the `docs:start` and `docs:end`
markers there is replaced. The method reference is one table: each method has a short
description and a real example for every language (PHP, Python, Node, browser, HTTP for any other
language). Code blocks carry a data-lang; the window highlights them when the docs open.

Writing rules for this file: sentence-case headings, plain active sentences, no em dashes, no
decorative bold, and say what happens rather than how good it is.
"""

import html
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parents[2]
INDEX = ROOT / "ui" / "index.html"

LANGS = [("php", "PHP"), ("python", "Python"), ("node", "Node"), ("browser", "Browser"), ("http", "HTTP")]
CODE_LANG = {"php": "php", "python": "python", "node": "js", "browser": "js", "http": "bash"}


def code(src, lang):
    return f'<pre class="code"><code data-lang="{lang}">{html.escape(src.strip(chr(10)))}</code></pre>'


def cmd(src, lang="bash"):
    return (
        f'<pre class="code cmd"><code data-lang="{lang}">{html.escape(src.strip())}</code>'
        '<button class="cc" data-cc aria-label="Copy"><svg class="i"><use href="#i-copy"/></svg></button></pre>'
    )


# ---------------------------------------------------------------- the method reference
# (id, title, description, {lang: example or None}, note shown under the tabs)
METHODS = [
    (
        "m-value",
        "glint(value): send a value",
        "Sends one event per value. Arrays, dictionaries, objects and models arrive as foldable JSON; an "
        "exception passed this way is shown as an exception with its stack. It returns a handle for "
        "the methods below.",
        {
            "php": """
$order = Order::with('items')->find($id);
glint($order);                       // one value
glint($request->all(), $order->total); // several, one event each
""",
            "python": """
order = db.orders.get(order_id)
glint(order)                         # one value
glint(request.json, order.total)     # several, one event each
""",
            "node": """
const order = await db.orders.find(orderId);
glint(order);                        // one value
glint(req.body, order.total);        // several, one event each
""",
            "browser": """
const cart = await fetch("/api/cart").then((r) => r.json());
glint(cart);
""",
            "http": """
curl -s localhost:23600/v1/events \\
  -d '{"kind":"core.value","payload":{"value":{"id":7,"total":129.5}}}'
""",
        },
        "",
    ),
    (
        "m-label",
        "label, colour, size, hide",
        "Change how the events you just sent look: a label to find them by, a colour (gray, green, "
        "orange, red, blue, purple), a smaller or larger row, or hide them. glint expect can match "
        "on labels, even ones set afterwards.",
        {
            "php": """
glint($order)->label('before save')->green();
glint($payload)->label('webhook')->small();
glint($secret)->hide();
""",
            "python": """
glint(order).label("before save").green()
glint(payload).label("webhook").small()
glint(secret).hide()
""",
            "node": """
glint(order).label("before save").green();
glint(payload).label("webhook").small();
glint(secret).hide();
""",
            "browser": """
glint(cart).label("cart on load").blue();
""",
            "http": """
# label and colour travel in meta
curl -s localhost:23600/v1/events \\
  -d '{"kind":"core.value","payload":{"value":{"id":7}},"meta":{"label":"before save","color":"green"}}'
""",
        },
        "",
    ),
    (
        "m-log",
        "log(message, fields, level)",
        "A log line with structured fields. Levels are trace, debug, info, warn, error and fatal; "
        "error and fatal count as failures.",
        {
            "php": """
Glint\\Glint::log('payment retried', ['order' => $order->id, 'attempt' => 2], 'warn');
""",
            "python": """
glint.log("payment retried", {"order": order.id, "attempt": 2}, level="warn")
""",
            "node": """
glint.log("payment retried", { order: order.id, attempt: 2 }, "warn");
""",
            "browser": """
glint.log("checkout step", { step: 2, coupon: form.coupon.value });
""",
            "http": """
curl -s localhost:23600/v1/events \\
  -d '{"kind":"core.log","payload":{"message":"payment retried","fields":{"attempt":2}},"meta":{"level":"warn"}}'
""",
        },
        "",
    ),
    (
        "m-table",
        "table(rows, columns)",
        "Rows as a table. Pass the columns to choose and order them; without them the keys of the "
        "first row are used.",
        {
            "php": """
Glint\\Glint::table($order->items->toArray(), ['sku', 'qty', 'price']);
""",
            "python": """
glint.table([{"sku": i.sku, "qty": i.qty, "price": i.price} for i in order.items])
""",
            "node": """
glint.table(order.items, ["sku", "qty", "price"]);
""",
            "browser": """
glint.table(cart.items, ["sku", "qty", "price"]);
""",
            "http": """
curl -s localhost:23600/v1/events \\
  -d '{"kind":"core.table","payload":{"rows":[{"sku":"A-1","qty":2},{"sku":"B-7","qty":1}]}}'
""",
        },
        "",
    ),
    (
        "m-exception",
        "exception(error)",
        "An error with its class, message and stack. The window shows the code around the line it "
        "was thrown from. glint(error) does the same.",
        {
            "php": """
try {
    $gateway->charge($order);
} catch (Throwable $e) {
    glint($e);                       // or Glint\\Glint::exception($e)
    throw $e;
}
""",
            "python": """
try:
    gateway.charge(order)
except Exception as err:
    glint(err)                       # or glint.exception(err)
    raise
""",
            "node": """
try {
  await gateway.charge(order);
} catch (err) {
  glint(err);                        // or glint.exception(err)
  throw err;
}
""",
            "browser": """
window.addEventListener("error", (e) => glint(e.error)); // already done for you; for caught errors:
try { renderCart(cart); } catch (err) { glint(err); }
""",
            "http": """
curl -s localhost:23600/v1/events -d '{"kind":"core.exception","payload":{
  "class":"TypeError","message":"coupon is null",
  "frames":[{"file":"/srv/shop/cart.js","line":11,"fn":"total"}]}}'
""",
        },
        "",
    ),
    (
        "m-measure",
        "measure(name, fn): time it, nest what it sends",
        "Runs fn, sends how long it took, and returns what fn returns. Everything sent while fn runs "
        "nests under the measure, inner measures too, so a run reads as a call tree. In Node and Python "
        "the nesting follows await; in the browser only the synchronous part of fn nests.",
        {
            "php": """
$total = Glint\\Glint::measure('pricing', function () use ($cart) {
    $rates = Glint\\Glint::measure('load rates', fn () => Rate::forCart($cart)); // nests
    return $cart->total($rates);
});
""",
            "python": """
def price():
    rates = glint.measure("load rates", lambda: Rate.for_cart(cart))  # nests
    return cart.total(rates)

total = glint.measure("pricing", price)
""",
            "node": """
const total = await glint.measure("pricing", async () => {
  const rates = await glint.measure("load rates", () => loadRates(cart)); // nests
  return cart.total(rates);
});
""",
            "browser": """
const html = glint.measure("render cart", () => renderCart(cart));
""",
            "http": """
# a measure is an event with a duration; children name it as parent
curl -s localhost:23600/v1/events -d '[
  {"id":"m1","kind":"core.measure","payload":{"name":"pricing","duration_ms":38.9}},
  {"kind":"sql.query","parent":"m1","payload":{"sql":"select * from rates","duration_ms":3.4}}]'
""",
        },
        "",
    ),
    (
        "m-pause",
        "pause(reason): stop until you answer",
        "Stops the program at this line until someone presses Continue in the window (or C), or a "
        "coding agent answers through MCP. It returns the value given with Continue, for example "
        '{"approve": true}, or nothing. Stop raises GlintStop. pause returns at once when Glint is '
        "off or unreachable, and on CI unless GLINT_FORCE_PAUSE is set; after 5 minutes it gives up "
        "and carries on.",
        {
            "php": """
$answer = Glint\\Glint::pause("refund {$order->total} EUR for order {$order->id}?");
if ($answer['approve'] ?? false) {
    $gateway->refund($order);
}
""",
            "python": """
answer = glint.pause(f"refund {order.total} EUR for order {order.id}?")
if answer and answer.get("approve"):
    gateway.refund(order)
""",
            "node": """
const answer = await glint.pause(`refund ${order.total} EUR for order ${order.id}?`);
if (answer?.approve) await gateway.refund(order);
""",
            "browser": """
const answer = await glint.pause("check the discount before charging");
if (answer?.discount) cart.discount = answer.discount;
""",
            "http": """
# 1. send the pause with an id you choose
curl -s localhost:23600/v1/events -d '{"id":"p-42","kind":"ctl.pause","payload":{"reason":"refund?"}}'
# 2. wait for the answer: 204 = still waiting (ask again), 200 = {"action":"continue","value":...}
curl -s "localhost:23600/v1/ctl/p-42?timeout_s=25"
""",
        },
        "",
    ),
    (
        "m-send",
        "send(kind, payload, meta): anything else",
        "Sends an event of any kind as it is. Use it for SQL queries from your own query logger, "
        "HTTP calls, jobs, or kinds of your own (prefix them with x-).",
        {
            "php": """
DB::listen(fn ($q) => Glint\\Glint::send('sql.query', [
    'sql' => $q->sql, 'bindings' => $q->bindings, 'duration_ms' => $q->time, 'conn' => $q->connectionName,
]));
""",
            "python": """
glint.send("sql.query", {"sql": sql, "bindings": params, "duration_ms": 3.4, "conn": "postgres"})
""",
            "node": """
glint.send("sql.query", { sql, bindings: params, duration_ms: 3.4, conn: "mysql" });
""",
            "browser": """
glint.send("x-shop.step", { step: "address", valid: form.checkValidity() });
""",
            "http": """
curl -s localhost:23600/v1/events \\
  -d '{"kind":"sql.query","payload":{"sql":"select * from orders where id = ?","bindings":[7],"duration_ms":3.4}}'
""",
        },
        "",
    ),
    (
        "m-flush",
        "flush(): make sure it was sent",
        "SDKs send in the background without slowing your program. A short script that exits right "
        "away is flushed for you on exit; call flush yourself before a hard exit or before checking "
        "results with glint expect.",
        {
            "php": "Glint\\Glint::flush();",
            "python": "glint.flush()",
            "node": "await glint.flush();",
            "browser": "glint.flush(); // also done when the page is hidden or closed",
            "http": "# each POST is stored before it returns",
        },
        "",
    ),
    (
        "m-configure",
        "configure: address, on/off, project",
        "Usually you need none of this: the defaults find glintd, and the project is the git "
        "repository's name. Environment variables do the same for every language: GLINT_URL, "
        "GLINT_ENABLED, GLINT_PROJECT.",
        {
            "php": "Glint\\Glint::configure(url: 'http://127.0.0.1:23600', enabled: true, project: 'shop');",
            "python": 'glint.configure(url="http://127.0.0.1:23600", enabled=True, project="shop")',
            "node": 'glint.configure({ url: "http://127.0.0.1:23600", enabled: true, project: "shop" });',
            "browser": '<script src="http://127.0.0.1:23600/v1/browser.js" data-project="shop"></script>',
            "http": 'curl -s localhost:23600/v1/events -d \'{"project":"shop","kind":"core.value","payload":{"value":1}}\'',
        },
        "",
    ),
]


# The language marks of the window's sprite (ui/tech_icons.py); http has none.
TAB_MARKS = {"php": "php", "python": "python", "node": "node", "browser": "chrome"}


def tab_mark(k):
    m = TAB_MARKS.get(k)
    return f'<svg class="ti" aria-hidden="true"><use href="#t-{m}"/></svg>' if m else ""


def method_card(mid, title, desc, examples):
    tabs = "".join(f'<button role="tab" data-tab="{k}">{tab_mark(k)}{n}</button>' for k, n in LANGS)
    panes = "".join(
        f'<div class="pane" data-pane="{k}"{"" if i == 0 else " hidden"}>{code(examples[k], "html" if (k == "browser" and examples[k].lstrip().startswith("<")) else CODE_LANG[k])}</div>'
        for i, (k, _) in enumerate(LANGS)
    )
    return f'<div class="method" id="{mid}"><h3><code>{html.escape(title.split(":")[0])}</code>{html.escape(title[len(title.split(":")[0]):].lstrip(":"))}</h3><p>{html.escape(desc)}</p><div class="tabbed"><div class="tabs" role="tablist">{tabs}</div>{panes}</div></div>'


# ---------------------------------------------------------------- sections
def sections():
    s = []
    s.append(("d-start", "Start", f"""
<h1>Glint shows what your programs did</h1>
<p class="lead">Values, logs, SQL, exceptions, timings and LLM calls from PHP, Python, Node and the browser arrive here as they happen, grouped by project and run. Your coding agent reads the same events.</p>
<h2>Install once</h2>
<p>On the first launch Glint asks whether to set up this Mac: click <b>Set up</b>. Later, click <b>Set up this Mac</b> in the line above the sections, on the first screen, or in Settings under This Mac. Then open a new terminal window and start a new agent session. Updates refresh what setup installed by themselves. The same from a terminal:</p>
{cmd("/Applications/Glint.app/Contents/Resources/bin/glint install")}
<p>This starts <code>glintd</code> at login, makes <code>glint()</code> a global in every PHP, Python and Node program, reports their uncaught errors, and tells the coding agents it finds (Claude Code, Cursor, VS Code, Windsurf, Gemini CLI, Codex, GitHub Copilot) about Glint. Open a new terminal, then check that everything answers:</p>
{cmd("glint doctor")}
<p>Building from source instead:</p>
{cmd("cargo build --release -p glintd -p glint-cli && target/release/glint install")}
<h2>Or try it on one project</h2>
<p>To try Glint without changing your shell, PHP, Python or agent settings, open the app and give Glint to one command, or to one terminal window. The <code>glint</code> command carries its own copy of the SDKs:</p>
{cmd("/Applications/Glint.app/Contents/Resources/bin/glint run -- npm test")}
{cmd('eval "$(/Applications/Glint.app/Contents/Resources/bin/glint env)"')}
<p>They set <code>NODE_OPTIONS</code>, <code>PYTHONPATH</code>, <code>PHP_INI_SCAN_DIR</code>, <code>GLINT_URL</code> and <code>GLINT_PROJECT</code> for that command or shell only. <code>glint run</code> stops the command after 60 seconds (<code>--timeout</code>) and prints what failed.</p>
<p class="aside">SDKs send nothing in production: when <code>APP_ENV</code> or <code>NODE_ENV</code> is <code>production</code>, or <code>GLINT_ENABLED=0</code>. Events never leave this machine.</p>
"""))
    s.append(("d-api", "Methods", """
<h2>Methods</h2>
<p>After <code>glint install</code>, <code>glint()</code> works in PHP, Python and Node without an import. In PHP the other methods live on <code>Glint\\Glint</code>; in Python, Node and the browser they hang off <code>glint</code>. Pick a language once and every example below follows it.</p>
""" + "".join(method_card(*m[:4]) for m in METHODS) + """
<p class="aside">A project that vendors an SDK itself (from <code>sdks/php</code>, <code>sdks/python</code> or <code>sdks/js</code> in the Glint repository) uses its own copy instead of the global one.</p>
"""))
    s.append(("d-nocode", "With no code", f"""
<h2>What Glint records with no code at all</h2>
<p>Uncaught errors. PHP still prints its error and exits with the same code, Python still prints the traceback, and a Node process still crashes as before. Glint only records them.</p>
<table class="ref">
<tr><td>PHP</td><td>uncaught exceptions and fatal errors (out of memory, a parse error in an included file). Works for scripts, php-fpm, Valet, Herd and <code>php -S -t public</code>. PHP skips the prepend file for a <code>php -S</code> router script: start that server with <code>glint php-serve</code> and the same arguments (<code>glint php-serve localhost:8000 router.php</code>), and <code>glint doctor</code> names a project script that does not. For <code>artisan serve</code> Glint loads it anyway.</td></tr>
<tr><td>Python</td><td>uncaught exceptions in any thread, and errors a program catches and logs (<code>logging.exception()</code>, any ERROR record), so a job that logs a failure and goes on is not silent.</td></tr>
<tr><td>Node</td><td>uncaught exceptions and unhandled promise rejections, and errors a program catches and logs: <code>console.error</code> from your own code, and the error level of pino, winston and electron-log.</td></tr>
<tr><td>Browser</td><td>with one tag in the page you are developing: uncaught errors, unhandled rejections, <code>console.error</code> and <code>console.warn</code>, failed requests and resources that failed to load.</td></tr>
</table>
{cmd('<script src="http://127.0.0.1:23600/v1/browser.js" data-project="shop"></script>', "html")}
<p>Pages on <code>localhost</code>, <code>127.0.0.1</code>, <code>*.localhost</code> or <code>*.test</code> can send. For a dev site with its own name, such as <code>*.ddev.site</code> or <code>site.local</code>, add it under Browser pages in Settings (<code>browser_origins</code>). Leave the tag out of production builds.</p>
<p>In Chrome, the Glint extension does the same with no tag and no setting: turn a site on in its popup and it adds the script to that site's pages, sends their events through the extension, and links their API calls to the page, also on other origins. Glint keeps a copy in <code>~/.glint/extension</code> (Settings, Browser pages, Chrome extension, or <code>glint extension</code>): open <code>chrome://extensions</code>, turn on Developer mode, choose Load unpacked and pick that folder (press ⌘⇧G in the picker and paste the path, since <code>~/.glint</code> is hidden). After an update to Glint, press the reload arrow on Glint there. The tag is still what Safari, Firefox, Playwright and CI runs use.</p>
<p>A wrapper around <code>fetch</code> or a logger that only passes its arguments on is skipped, so an event names the line that called it, and requests and logs keep the next five callers. Name a wrapper the SDK misses with <code>GLINT_ORIGIN_SKIP=ledgered,withRetry</code> (in the browser: <code>data-origin-skip</code> on the tag).</p>
<p>A request to this machine that finds nothing listening (a script polling a server that is still starting) is recorded as a warning, not a failure.</p>
<p class="aside">Frameworks catch exceptions to render an error page, so those are never uncaught. Glint hooks into WordPress, Laravel, Symfony, Django, Flask, FastAPI, Celery, RQ, Express and Next.js to report them anyway (see each one's page). For another framework, call <code>glint($e)</code> in its error handler.</p>
"""))
    s.append(("d-tests", "Tests and logged errors", """
<h2>Test runs and errors a program logs</h2>
<p>A failing test is not a crash: the runner catches it, prints <code>FAIL</code> and goes on. Glint reads the results from the runner itself, with no reporter, plugin or config in your project:</p>
<table class="ref">
<tr><td>Python</td><td>pytest (pytest-xdist too) and unittest (<code>python -m unittest</code>, Django's test runner)</td></tr>
<tr><td>Node</td><td>jest, vitest, mocha, <code>node --test</code> and Playwright Test</td></tr>
<tr><td>Browser runners</td><td>Cypress, with one line of opt-in in <code>cypress.config</code> (see the docs)</td></tr>
<tr><td>PHP</td><td>PHPUnit 10 and later, and Pest. For PHPUnit 9, run it with <code>glint run</code>.</td></tr>
</table>
<p>Each failing test arrives as one failure: the test's name, the file and line of the assertion that failed, expected and actual when it compared two values, and the error with its stack. Passing tests are not sent one by one; the run ends with one summary that names it, such as <code>pytest: 2 failed, 41 passed in 3.2 s</code>, and the run is listed under Test runs. Workers and the servers a test starts report into the same run. <code>GLINT_TESTS=off</code> turns this off.</p>
<p>Another runner, or one Glint cannot hook into: run it through <code>glint run</code>. It keeps the output and exit code as they are, reads the JUnit XML files the command wrote, and as a last resort the common <code>FAIL</code> lines and summary lines of its output. When the tests pass, <code>glint run</code> exits 0 even if the app failed inside them: a stub that answers 401 or a dead port the tests use on purpose is expected in tests, and its summary says so. A program that is not a test command exits 1 when Glint recorded a failure.</p>
""" + cmd('glint run -- npx playwright test\nglint junit build/test-results/test/*.xml') + """
<h3>Errors a program catches and logs</h3>
<p>An app that catches its errors and writes them to a log never crashes, so nothing of it reached Glint. These now arrive marked <b>handled</b>: they show in Problems grouped like any failure, and the row says the program caught them.</p>
<table class="ref">
<tr><td>Python</td><td><code>logging</code> at ERROR and up, <code>logger.exception()</code> with its traceback</td></tr>
<tr><td>Node</td><td><code>console.error</code> called from your own code (a library's own messages stay out), pino's error and fatal, winston's error, electron-log's error</td></tr>
<tr><td>PHP</td><td>Laravel's log with no setup. Other Monolog loggers need one line where the logger is built: <code>$logger-&gt;pushHandler(new \\Glint\\MonologHandler());</code></td></tr>
</table>
<p>An app that writes errors to its own file, or <code>error_log()</code> going to a file: follow that file, and each error line with the stack under it becomes an event.</p>
""" + cmd('glint tail ~/Library/Logs/MyApp/main.log') + """
<p>It waits for a file the app creates later and starts over after rotation. Only error lines count: an upper-case <code>FAIL</code>, a failure count above zero or an error word, never a line that says <code>error: null</code>, <code>0 errors</code> or ok. For other formats, <code>--error-pattern</code> and <code>--ok-pattern</code> decide. A Node app that prints failures with <code>console.log</code>: set <code>GLINT_LOG_PATTERN</code> to a regex, and matching lines count too. Handled errors stay out of the status line; Glint keeps no info or debug lines.</p>
"""))
    s.append(("d-replay", "Replay and tests", f"""
<h2>Replay a request, and a test from it</h2>
<p>Every request a framework served (Laravel, Symfony, Django, Flask, FastAPI, Express, Next.js, a <code>node:http</code> server, WordPress, or an OpenTelemetry server span) keeps its method, URL, headers and body, the body up to 64 KB and without multipart uploads. Secrets are redacted before storing, like everywhere else. A request run's actions sit in one row under its title, and act on the whole request:</p>
<ul>
<li><b>Copy as curl</b> gives it as a command. A redacted value is a shell variable, so the command stops with <code>redacted by Glint, set PASSWORD</code> until you export it.</li>
<li><b>Replay</b> sends it again and shows the answer as a new run, listed under the original with its status. Glint asks for each redacted value first (it goes to the app in that request only and is not stored) and asks before sending anything but GET, HEAD or OPTIONS again.</li>
<li><b>Copy as test</b> gives a regression test that sends the recorded request and fails while the app still answers 5xx: pytest with <code>requests</code>, Jest or Vitest with <code>fetch</code>, or PHPUnit, with Laravel's HTTP test helpers in a Laravel app, or node:test or Mocha with <code>node:assert</code>. The runner is decided: the one you chose for the project, else the runner Glint saw run its tests, else its files (<code>artisan</code>, <code>phpunit.xml</code>, the test script in <code>package.json</code>, <code>pytest.ini</code>, …), else the language of its events. The quiet menu next to the button shows it and picks another for this project. <code>APP_URL</code> points the test at another address.</li>
</ul>
<p><b>Copy for agent</b> copies a failed run's failure with its stack and run id, for a coding agent. On a failed run that is not a request, <b>Copy as test</b> gives a unit test that calls the failing function with the values its frame recorded, and fails while it still raises. A value that is not a literal, such as an object, is left for you to build, with what Glint recorded next to it.</p>
<p>Replay goes only to this machine: <code>localhost</code>, <code>*.localhost</code>, <code>127.0.0.1</code>, <code>::1</code>, <code>0.0.0.0</code> or <code>host.docker.internal</code>, read from the recorded URL with no DNS lookup, and only over <code>http://</code>. Glint never writes a test into your project; you paste it where it belongs. Each test names the Glint run it came from, and reads redacted values from the environment.</p>
<p>A coding agent gets the same through MCP: <code>glint_runs run=&lt;run&gt; action=curl</code> or <code>action=replay</code>, and <code>glint_last_error action=test</code>. The rules are in <code>docs/PROTOCOL.md</code> §7.3.</p>
"""))
    s.append(("d-wp", "WordPress", f"""
<h2>WordPress</h2>
<p>A WordPress site on this machine needs no plugin. Glint recognises a WordPress request and hooks in before WordPress loads, so every page, admin screen, REST call and cron run reports on its own:</p>
<table class="ref">
<tr><td>the request</td><td>method and path first, and at the end a summary: response code, time, number of queries, memory, the template file, the conditional tags that were true, the main query, and per plugin and theme how many queries it ran, their time and its warnings and errors</td></tr>
<tr><td>phases</td><td>the request as a call tree: WordPress core, plugins, theme setup, init, request and main query, admin or REST, template_redirect and rendering the template, each with its time, so a slow page shows where the time went. Nothing is wrapped: <code>remove_action()</code> keeps working.</td></tr>
<tr><td>SQL</td><td>every <code>$wpdb</code> query with the theme or plugin line that caused it and the rows it returned; database errors count as failures. Timings appear when <code>SAVEQUERIES</code> is on in <code>wp-config.php</code>.</td></tr>
<tr><td>errors</td><td>each <code>WP_Error</code> as it is created, <code>_doing_it_wrong()</code>, deprecation notices from themes and plugins, and PHP warnings</td></tr>
<tr><td>which hook</td><td>every query, error, notice, warning and uncaught exception says which hook was running (<code>save_post → my_plugin_sync</code>) and which plugin or theme the code belongs to</td></tr>
<tr><td>mail</td><td>what <code>wp_mail()</code> sends (to, subject, body) and mail that failed, with the reason</td></tr>
<tr><td>HTTP</td><td>calls made with <code>wp_remote_get()</code> and friends; failed ones count as failures</td></tr>
<tr><td>REST</td><td>responses with an error status, with the route and WordPress's error code. The block editor saves over REST, so "Updating failed" arrives here with the reason.</td></tr>
<tr><td>browser</td><td>the browser script on the front end, in wp-admin and on the login page, so JavaScript errors, failed requests and console errors arrive too</td></tr>
<tr><td>block editor</td><td>invalid blocks, with the saved HTML and what the editor expected, and the editor's error notices</td></tr>
</table>
<p>The editor heartbeat that runs every 15 to 60 seconds is left out. A site whose <code>WP_ENVIRONMENT_TYPE</code> is <code>production</code> is left alone. To keep only some of this, set <code>GLINT_WP</code> (a constant in <code>wp-config.php</code> or an environment variable) to a list such as <code>requests,errors,mail,rest,editor</code>; add <code>hooks</code> to count every action and filter that fired; <code>off</code> turns it all off. WP-CLI commands are reported when <code>GLINT_WP_CLI</code> is set.</p>
<h3>Methods for your code</h3>
{code("""use Glint\\WordPress;

WordPress::post($post_id);          // the post with its fields, meta, terms and permalink
WordPress::user();                  // the current user: roles, capabilities that are on, meta
WordPress::query();                 // the main WP_Query: vars, the SQL it ran, the posts it found
WordPress::query($custom_query);    // or any WP_Query
WordPress::hooks('save_post');      // what listens to a hook: priority, callback, file and line
WordPress::template();              // the template file in use and the theme
WordPress::conditionals();          // is_single, is_admin and the other tags that are true now
WordPress::options('siteurl', 'permalink_structure');
WordPress::queries();               // every query of this request as a table (needs SAVEQUERIES)""", "php")}
<p>Plain <code>glint()</code>, <code>Glint\\Glint::measure()</code> and <code>Glint\\Glint::pause()</code> work in themes and plugins as everywhere else. A pause in a template stops the page until you continue it here.</p>
"""))
    s.append(("d-docker", "Docker and remote", f"""
<h2>Docker and remote machines</h2>
<p>Code in a container or on another machine has no <code>glint install</code>, and 127.0.0.1 there is not this Mac. Run <code>glint docker</code> in the project folder. It writes a copy of the SDKs to <code>~/.glint/sdk/container</code> and prints the lines to add to the service in <code>docker-compose.yml</code>:</p>
{cmd("glint docker                 # compose; --run for docker run, --devcontainer, --ssh HOST")}
{code("""    volumes:
      - /Users/me/.glint/sdk/container:/opt/.glint/sdk:ro
    environment:
      GLINT_URL: http://host.docker.internal:23600
      GLINT_PROJECT: shop
      GLINT_PATH_MAP: /var/www/html:/Users/me/shop
      PHP_INI_SCAN_DIR: ":/opt/.glint/sdk/php/conf.d"
    extra_hosts:
      - host.docker.internal:host-gateway""", "yaml")}
<p>Recreate the container and <code>glint()</code> works in PHP, Python and Node there, and uncaught errors arrive as they do on the Mac. <code>PHP_INI_SCAN_DIR</code> loads the prepend file, <code>PYTHONPATH</code> runs a <code>sitecustomize.py</code>, and <code>NODE_OPTIONS</code> imports the global; the command sets only the ones for the languages it finds in the folder (<code>--lang</code> to choose).</p>
<table class="ref">
<tr><td><code>GLINT_URL</code></td><td>where glintd is. Inside a container the SDKs already try <code>http://host.docker.internal:23600</code> when it is not set.</td></tr>
<tr><td><code>GLINT_PROJECT</code></td><td>the project. A path like <code>/var/www/html</code> does not say which repository it is, so the command names the git repository of this folder.</td></tr>
<tr><td><code>GLINT_PATH_MAP</code></td><td><code>container path:Mac path</code>, several separated by commas. glintd rewrites file paths and stack frames with it, so the source view and Open in editor show the files on this Mac. Use <code>--app-dir</code> when your compose file mounts the code somewhere else.</td></tr>
</table>
<h3>Docker on Linux</h3>
<p>Docker Desktop on a Mac passes <code>host.docker.internal</code> to the Mac's 127.0.0.1, so nothing else is needed there. On Linux, <code>host-gateway</code> is the Docker bridge, which glintd does not listen on. Set <code>remote_addr</code> in Settings, or in <code>~/.glint/config.toml</code>, to the bridge address and restart glintd:</p>
{code('remote_addr = "172.17.0.1:23600"', "toml")}
<p>That address only takes events: a program there can send and wait for its own pause, and cannot read events, settings or files. glintd retries every 10 seconds when Docker creates the bridge after it started. Do not use <code>0.0.0.0</code>: every network this machine is on could then write events.</p>
<h3>Dev containers</h3>
<p><code>glint docker --devcontainer</code> prints <code>mounts</code>, <code>runArgs</code> and <code>containerEnv</code> for <code>.devcontainer/devcontainer.json</code>. The path map there is <code>${{containerWorkspaceFolder}}:${{localWorkspaceFolder}}</code>, so it fits any checkout.</p>
<h3>A container you cannot recreate</h3>
<p><code>glint docker --live web</code> puts Glint into the running container <code>web</code> without recreating it (PHP with Apache, php-fpm or the CLI). It copies the SDK in, adds an ini file with <code>auto_prepend_file</code> and reloads the server gracefully. The path map comes from the container's bind mounts, so mounted plugins and themes open here too. <code>glint docker --live web --undo</code> takes it out again.</p>
<h3>SSH</h3>
<p>Keep glintd on the Mac and open a reverse tunnel, so 127.0.0.1:23600 on the remote machine reaches it:</p>
{cmd("ssh -R 23600:127.0.0.1:23600 devbox")}
<p>Or put <code>RemoteForward 23600 127.0.0.1:23600</code> under the host in <code>~/.ssh/config</code>; VS Code Remote SSH reads that file too. <code>glint docker --ssh devbox</code> prints the commands that copy the SDK there and the lines for the remote shell profile. Set <code>GLINT_PATH_MAP</code> only when the same code is also on the Mac; otherwise the files open only on the remote machine.</p>
"""))
    s.append(("d-laravel", "Laravel", f"""
<h2>Laravel</h2>
<p>A Laravel app needs no package and no code. When <code>public/index.php</code>, <code>artisan serve</code>, an artisan command or a queue worker runs inside a Laravel app, Glint hooks in as the app boots and reports:</p>
<table class="ref">
<tr><td>the request</td><td>one run per request with a summary at its root: method, route, controller action, views, response code, time, memory and number of queries. Everything else nests under it, so the call tree shows the request.</td></tr>
<tr><td>SQL</td><td>every query with its bindings, time, connection and the line in your app that ran it. A query from a Blade view points at the template, not the compiled file.</td></tr>
<tr><td>exceptions</td><td>what the exception handler reports, with the request: URL, route, action and input (passwords, tokens and keys hidden)</td></tr>
<tr><td>logs</td><td>everything written with <code>Log::</code>, at its level, with the line that wrote it</td></tr>
<tr><td>queue jobs</td><td>in a worker each job is a run of its own, with its SQL and exception under it; a failed job counts as a failure. A job on the sync driver nests under the request that dispatched it.</td></tr>
<tr><td>HTTP calls</td><td>calls of the HTTP client (<code>Http::get()</code> and friends) that failed: connection errors, 4xx and 5xx</td></tr>
<tr><td>phases</td><td>the request as a call tree: bootstrap, global middleware, the controller (route middleware included), rendering from the first view, sending the response and terminating, each with its time and the queries, logs and exceptions that happened in it. Marked by Laravel's own events: nothing is wrapped, so <code>Event::forget()</code> keeps working.</td></tr>
<tr><td>whose code</td><td>every query, exception and log names the component behind it: <code>package vendor/name</code> for a package in <code>vendor/</code>, <code>app</code> for your code, nothing for Laravel itself (and the Symfony, Guzzle, Monolog, Carbon, Doctrine and PSR packages it runs on). The request's root, and each job's, counts queries, query time and warnings or errors per component, busiest first.</td></tr>
</table>
<p>How it gets in: Laravel defines its <code>env()</code> helper only when none exists and calls it while the configuration loads. Glint defines an identical <code>env()</code> first and hooks in on that first call. With a cached configuration (<code>php artisan config:cache</code>) the call never happens. Clear the cache in development, or require the SDK with Composer, and Laravel discovers its service provider:</p>
{cmd("composer require --dev glint/glint")}
<p>An app with <code>APP_ENV=production</code> is left alone. <code>GLINT_LARAVEL=off</code> in the environment turns the integration off.</p>
"""))
    s.append(("d-symfony", "Symfony", f"""
<h2>Symfony</h2>
<p>A Symfony app needs no bundle and no code. When <code>public/index.php</code>, <code>bin/console</code> or <code>messenger:consume</code> runs inside a Symfony app, Glint hooks into the kernel once it boots and reports:</p>
<table class="ref">
<tr><td>the request</td><td>one run per request with a summary at its root: method, route pattern, controller, response code, time, memory and number of queries. Everything else nests under it.</td></tr>
<tr><td>SQL</td><td>every Doctrine DBAL query (DBAL 3.2 and later, also under the ORM) with its bindings, time, connection and the line in your app that ran it; a failed query counts as a failure</td></tr>
<tr><td>exceptions</td><td>what the kernel turns into an error page, with the request: URL, route and controller. 404, 403 and other 4xx answers are left out. Errors of console commands too.</td></tr>
<tr><td>Messenger</td><td>in a worker each message is a run of its own, named <code>job App\\Message\\SendInvoice</code>, with its SQL and the handler's exception under it; a failed message counts as a failure. The worker's polling between messages is not sent.</td></tr>
<tr><td>phases</td><td>the request as a call tree: boot, <code>kernel.request</code> (its listeners: routing, security), the controller, rendering from the first Twig template, <code>kernel.view</code>, <code>kernel.exception</code>, <code>kernel.response</code> and <code>kernel.terminate</code>, each with its time and the queries and exceptions that happened in it. Glint adds its own first listener to each kernel event and, when the controller has Twig, a profiler extension; no listener of yours is wrapped, so <code>removeListener()</code> keeps working.</td></tr>
<tr><td>whose code</td><td>every query and exception names the component behind it: <code>package vendor/name</code> for a package in <code>vendor/</code>, <code>app</code> for your code, nothing for Symfony, Doctrine and Twig themselves. The request's root, and each message's, counts queries, query time and errors per component, busiest first.</td></tr>
</table>
<p>How it gets in: <code>public/index.php</code> and <code>bin/console</code> start through Symfony Runtime, which creates the runtime class named in <code>APP_RUNTIME</code>. When the app uses the default runtime and <code>APP_RUNTIME</code> is not set, Glint names its own copy of it, which hands the kernel to Glint before running it. An app with another runtime (FrankenPHP worker mode, Swoole, RoadRunner, Bref) or without Symfony Runtime (before Symfony 5.3) gets uncaught errors only.</p>
<p>An app with <code>APP_ENV=prod</code> or <code>production</code> is left alone. <code>GLINT_SYMFONY=off</code> in the environment turns the integration off.</p>
"""))
    s.append(("d-django", "Django", f"""
<h2>Django</h2>
<p>A Django project needs no middleware and no settings. Glint hooks in when Django's request handler loads, under <code>runserver</code>, gunicorn, uvicorn or any other server, sync or async:</p>
<table class="ref">
<tr><td>the request</td><td>one run per request with a summary at its root: method, route, view, response code, time, memory and number of queries, and per app and package its queries, their time and its warnings and errors</td></tr>
<tr><td>phases</td><td>the request as a call tree: middleware, the view (named by its dotted path), rendering its template, response middleware, each with its time and what ran in it, so a slow page shows where the time went</td></tr>
<tr><td>SQL</td><td>every query of every database connection with its parameters, time, rows, the line in your code that ran it and whose code it was (<code>app shop</code> for your app's label, <code>package rest_framework</code> for a third-party one); a failed query counts as a failure</td></tr>
<tr><td>exceptions</td><td>what Django turns into an error page, with the request it happened in, under the view it escaped from, and the app or package it came from</td></tr>
<tr><td>logs</td><td>records of your own loggers, and warnings and errors of Django's, with the line that wrote them and its app or package</td></tr>
<tr><td>HTTP calls</td><td>calls made with <code>requests</code> or <code>httpx</code> that failed: connection errors, 4xx and 5xx</td></tr>
</table>
<p>It works through the Python shim from <code>glint install</code>, so a virtual environment needs nothing either. <code>GLINT_FRAMEWORKS=off</code> turns the framework hooks off.</p>
"""))
    s.append(("d-flask", "Flask and FastAPI", f"""
<h2>Flask and FastAPI</h2>
<p>Flask, FastAPI and other Starlette apps report on their own, like Django:</p>
<table class="ref">
<tr><td>the request</td><td>one run per request with a summary at its root: method, route, endpoint, response code, time, memory and number of queries, and per module and package its queries, their time and its warnings and errors</td></tr>
<tr><td>phases</td><td>Flask: before request (<code>before_request</code> functions), the view, rendering its template, after request, teardown. FastAPI and Starlette: middleware, dependencies (when the route has any), the endpoint, the response. Each with its time and what ran in it.</td></tr>
<tr><td>SQL</td><td>every statement that goes through SQLAlchemy (also Flask-SQLAlchemy and SQLModel), with its parameters, time, rows, the line in your code that ran it and whose code it was (<code>app shop</code>, <code>package acme</code>)</td></tr>
<tr><td>exceptions</td><td>unhandled exceptions, with the request they happened in, under the view or endpoint they escaped from</td></tr>
<tr><td>logs</td><td>records of your own loggers, with the line that wrote them and its module or package</td></tr>
<tr><td>HTTP calls</td><td>calls made with <code>requests</code> or <code>httpx</code> that failed</td></tr>
</table>
<p>Async endpoints keep their request: what an awaited function sends still nests under it.</p>
"""))
    s.append(("d-workers", "Celery and RQ", f"""
<h2>Celery and RQ</h2>
<p>Task queues need no code either. When a worker imports Celery or RQ, Glint hooks in, and each task or job the worker runs is a run of its own:</p>
<table class="ref">
<tr><td>the task</td><td>a summary at the root of the run, named <code>task shop.tasks.send_mail</code> for Celery and <code>job shop.jobs.resize</code> for RQ, with <code>→ failed</code> when it raised: id, queue, arguments, time, memory and number of queries, and per module and package its queries, their time and its warnings and errors</td></tr>
<tr><td>exceptions</td><td>what the task raised, once, with the task name and id; the worker's own log line of it is not sent again. A Celery retry (<code>self.retry()</code>) is named <code>→ retry</code> and is not a failure.</td></tr>
<tr><td>SQL and logs</td><td>queries through Django or SQLAlchemy and records of your own loggers belong to the task's run, each with whose code it was. The worker's own chatter below warnings is left out.</td></tr>
</table>
<p>Celery is hooked through its task signals (<code>task_prerun</code>, <code>task_failure</code>, <code>task_postrun</code>), in every pool: prefork, threads, solo, gevent. RQ is hooked in <code>Job.perform</code>, so forking workers, <code>SimpleWorker</code> and queues with <code>is_async=False</code> all report. A task run inline (Celery's eager mode, an RQ queue with <code>is_async=False</code>) inside a request nests under that request instead. <code>GLINT_FRAMEWORKS=off</code> turns these hooks off, like the other Python ones.</p>
"""))
    s.append(("d-express", "Express", f"""
<h2>Express and other Node servers</h2>
<p>Every HTTP server in a Node process reports its requests: Express, Fastify, Koa or plain <code>node:http</code>. For Express, Glint also knows the route and catches errors:</p>
<table class="ref">
<tr><td>the request</td><td>one run per request with a summary at its root: method, route pattern, response code, time, memory and number of queries</td></tr>
<tr><td>phases</td><td>the request as a call tree: each middleware by its function name when it took a millisecond or sent something (the quick ones fold into one <code>middleware</code> phase), the route (<code>route GET /orders/:id</code>), <code>res.render</code> of a view, your error handler and the response, each with its time and the parent of what ran in it. Your middleware and routers stay the functions you registered.</td></tr>
<tr><td>whose code</td><td>every query, exception and failed call names the code behind it: <code>app</code> for your project, <code>package name</code> for a package in node_modules (a session store, an auth library), nothing for Express itself. A query a driver or ORM runs belongs to the code that called it. The summary counts queries, query time and problems per component, busiest first.</td></tr>
<tr><td>SQL</td><td>queries of <code>pg</code>, <code>mysql2</code>, <code>node:sqlite</code>, <code>better-sqlite3</code> and Prisma with their values, time, rows and the line in your code that ran them, also through a pool. A failed query counts as a failure.</td></tr>
<tr><td>exceptions</td><td>errors that reach Express's error handling (thrown in a route or passed to <code>next(err)</code>), with the request. Glint looks before your own error handler, which still runs.</td></tr>
<tr><td>HTTP calls</td><td><code>fetch()</code> calls that failed: network errors, 4xx and 5xx</td></tr>
</table>
<p>This comes with the Node shim from <code>glint install</code> (<code>NODE_OPTIONS</code>). Prisma runs its queries in its own engine, so Glint hooks the client: each query arrives with its SQL, its values and time, and the line in your code that called Prisma. Your own <code>log</code> settings and <code>$on</code> listeners keep working, and nothing is printed that you did not ask for. A client created with a driver adapter sends its queries through pg or better-sqlite3, which report them, so each query is counted once; its line is then whatever the driver reports.</p>
<p>Fastify, Koa and plain <code>node:http</code> servers get the summary and whose code, without phases.</p>
<p><code>GLINT_FRAMEWORKS=off</code> turns these hooks off; <code>NODE_ENV=production</code> turns Glint off.</p>
"""))
    s.append(("d-next", "Next.js", f"""
<h2>Next.js</h2>
<p><code>next dev</code> reports each page and route handler request as a run, with the SQL of <code>pg</code>, <code>mysql2</code>, <code>node:sqlite</code>, <code>better-sqlite3</code> and Prisma under it, failed <code>fetch()</code> calls, and the errors Next.js prints for a route, with the request. Requests for <code>/_next/</code> assets are left out. Each query and error names the code behind it (<code>app</code>, or <code>package name</code>), and the summary counts them per component.</p>
<p>The run has no phases: Next.js gives its render timings only to an OpenTelemetry tracer, and taking that place would stop your own OpenTelemetry or Sentry setup from registering. To see them, export your app's traces to Glint's OTLP receiver (<code>OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4318</code> with <code>@vercel/otel</code> in <code>instrumentation.js</code>): each request then arrives with Next.js' own spans as its call tree.</p>
<p>For the browser side, add the browser script to the root layout in development:</p>
{code("""// app/layout.js
export default function RootLayout({ children }) {
  return (
    <html lang="en">
      <head>
        {process.env.NODE_ENV === "development" && (
          <script src="http://127.0.0.1:23600/v1/browser.js" data-project="shop" />
        )}
      </head>
      <body>{children}</body>
    </html>
  );
}""", "js")}
"""))
    s.append(("d-vite", "Vite", f"""
<h2>Vite</h2>
<p>The Vite plugin puts the browser script on the dev server's pages with the right project name, so the browser's errors, failed requests and <code>window.glint()</code> markers arrive here. A production build stays as it is.</p>
{code("""// vite.config.js
import glint from "glint-sdk/vite"; // sdks/js in the Glint repository, or ~/.glint/sdk/js

export default { plugins: [glint()] };""", "js")}
<p>Options: <code>glint({{ project: "shop", url: "http://127.0.0.1:23600" }})</code>. Without them the project is the git repository's name and the address comes from <code>GLINT_URL</code>.</p>
"""))
    s.append(("d-electron", "Electron", f"""
<h2>Electron</h2>
<p>An Electron app in development reports with nothing added to it. Electron reads <code>NODE_OPTIONS</code> while it runs unpackaged, so Glint's Node shim loads into <code>electron .</code>, <code>npm start</code>, electron-forge and <code>electron-vite dev</code>, and from the main process it reaches the rest.</p>
<table class="ref">
<tr><td>Main process</td><td><code>glint()</code>, uncaught errors with the failing frame's values, unhandled promise rejections, renderers and helpers that crash</td></tr>
<tr><td>Renderers</td><td>uncaught errors, <code>console.error</code>, failed requests and <code>window.glint()</code>, like a dev web page</td></tr>
<tr><td>Utility processes</td><td><code>glint()</code> and uncaught errors with values</td></tr>
</table>
<p>Each process is a run of its own: <code>Electron main</code>, <code>Electron renderer: index.html</code> (or the dev server address) and <code>Electron utility: worker.js</code>. Pages send their events to the main process, so context isolation, sandboxed renderers and a strict Content-Security-Policy all work. Only the app's own pages get the script, never a website a window opens.</p>
<p>A packaged app ignores <code>NODE_OPTIONS</code>, so nothing of this runs in a build you ship. <code>GLINT_ELECTRON=off</code> turns it off in development too.</p>
<h3>Run it hidden</h3>
<p><code>glint run</code> starts a program for a while, stops it, and prints what failed. Coding agents use it to run a test command, or to try an Electron app without opening windows over your work. Everything the program sends goes into one run, and for a test command Glint reads its JUnit XML or <code>FAIL</code> lines when no runner hook reported (see Tests and logged errors):</p>
{cmd("glint run --timeout 20 -- npm start")}
<p>Windows stay hidden and unfocused, the app stays out of the Dock, an uncaught main-process error goes to the terminal instead of a dialog box, and <code>userData</code> is a temporary folder, so it runs next to your own copy. At the time limit, on Ctrl-C or when it exits, Glint stops only the processes the program started. The exit status is the program's when it failed, else 1 when Glint recorded a failure, else 0. <code>--show</code> leaves the windows alone.</p>
"""))
    s.append(("d-rn", "React Native", f"""
<h2>React Native</h2>
<p>An Expo or React Native app in development reports uncaught errors, unhandled promise rejections, <code>console.error</code> and <code>console.warn</code>, failed <code>fetch</code> and XHR requests, and <code>glint()</code> markers. Stacks are mapped back to your source files by Metro, and each event names the platform and device, such as <code>iOS 18.2 simulator (iPhone)</code>. Syntax errors and imports that do not resolve, the red box, come from Metro itself with the file and line. A release build has nothing of Glint in it.</p>
{code("""// metro.config.js
const {{ getDefaultConfig }} = require("expo/metro-config"); // bare React Native: @react-native/metro-config
const {{ withGlint }} = require("glint-sdk/metro"); // npm i -D ~/.glint/sdk/js

module.exports = withGlint(getDefaultConfig(__dirname));""", "js")}
<p>Restart Metro after changing its config. If you cannot change <code>metro.config.js</code>, put <code>import "glint-sdk/react-native";</code> on the first line of <code>index.js</code> instead.</p>
<table class="ref">
<tr><td>iOS simulator</td><td>works as is: it shares this Mac's network</td></tr>
<tr><td>Android emulator</td><td>works as is: the app reaches glintd at <code>10.0.2.2</code>. Metro also runs <code>adb reverse tcp:23600 tcp:23600</code> for attached devices.</td></tr>
<tr><td>Android phone on USB</td><td>works after <code>adb reverse</code>, which Metro runs when it starts; run it again for a phone plugged in later. Prefer this to Wi-Fi.</td></tr>
<tr><td>iPhone, or a phone on Wi-Fi</td><td>needs the phones listener: <code>glint devices on</code>, or Settings, Phones on Wi-Fi. It listens on every network of this Mac with a new token that Metro hands to the app, takes events only, and runs until you turn it off or glintd stops; a line in this window says so while it is on. Anyone on that network who asks Metro for the token can then add events, which your agents read, so turn it off when you are done.</td></tr>
</table>
<p>Hermes does not let a program read its own local variables, so exceptions arrive without frame values; put <code>glint(value)</code> where you need one.</p>
"""))
    s.append(("d-otel", "OpenTelemetry", f"""
<h2>Any language through OpenTelemetry</h2>
<p>Go, Java and Kotlin, .NET, Ruby and Rust have no Glint SDK yet. Their OpenTelemetry instrumentation reports to Glint instead: glintd takes OTLP over HTTP on its own port. Point the exporter there and keep everything else as it is:</p>
{cmd("""export OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:23600
export OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf
export OTEL_SERVICE_NAME=shop""")}
<p>Protobuf and JSON are both read, plain or gzip; gRPC is not, so set the protocol when an SDK defaults to it. No header is needed from a program on this machine, and a web page can never send OTLP to Glint.</p>
<table class="ref">
<tr><td>Java, Kotlin</td><td>the OpenTelemetry Java agent: <code>java -javaagent:opentelemetry-javaagent.jar -jar app.jar</code>. Spring, servlet containers, JDBC, HTTP clients and logging, with no code change.</td></tr>
<tr><td>.NET</td><td>automatic instrumentation: run the app through <code>instrument.sh</code>. ASP.NET Core, HttpClient, SQL clients and <code>ILogger</code>.</td></tr>
<tr><td>Go</td><td>no agent: wrap the handler in <code>otelhttp.NewHandler</code> and set up the SDK with the <code>otlptracehttp</code> exporter. <code>examples/otel/go</code> is a complete service. Record errors with <code>span.RecordError(err, trace.WithStackTrace(true))</code> to get the stack.</td></tr>
<tr><td>Ruby</td><td><code>opentelemetry-sdk</code>, <code>opentelemetry-exporter-otlp</code> and <code>opentelemetry-instrumentation-all</code>, then <code>OpenTelemetry::SDK.configure {{ |c| c.use_all }}</code>.</td></tr>
<tr><td>Rust</td><td><code>opentelemetry-otlp</code> with the <code>http-proto</code> feature and <code>tracing-opentelemetry</code>.</td></tr>
</table>
<p>A trace is a run, and its root span is the run's summary, <code>GET /orders/{{id}} → 500</code> for a request. Child spans form the call tree, database spans are SQL queries, failed outgoing calls are failed requests, and exceptions arrive with their stack, located at the first line of your code. Error logs are errors the program caught and logged. Info and warning logs are kept only inside a run, and metrics are dropped: Glint is not a log or metrics store. The project is <code>service.name</code>.</p>
"""))
    s.append(("d-tree", "Call tree", f"""
<h2>Call tree and timing</h2>
<p>Wrap work in <code>measure()</code> and everything it sends nests under it. A checkout request then reads <code>checkout → load order → select …</code> instead of a flat list. Click the arrow left of a row to fold it. The bars on the right are a small waterfall: where in the run each piece started and how long it took. OpenTelemetry spans nest the same way.</p>
{code('''Glint\\Glint::measure('checkout', function () use ($id) {
    $order = Glint\\Glint::measure('load order', fn () => Order::find($id)); // its SQL nests here
    glint($order)->label('order');
});''', "php")}
"""))
    s.append(("d-diff", "Compare and findings", f"""
<h2>Compare with the last good run</h2>
<p>A failed run has <b>Compare with last good run</b> in its action row under the title. Glint finds the newest run of the same thing that passed in this project and lists what differed, most telling first: values sent with <code>glint()</code> (by label and line), SQL statements with their bindings, row counts and errors, outgoing HTTP calls and their status, log lines seen in only one of the two, timings that changed three times or more, and the values the failing frame held. Steps the passing run took after the failed one stopped are counted, not listed.</p>
<table class="ref">
<tr><td>request</td><td>same method and route; ids in the path are blanked (<code>/orders/771</code> and <code>/orders/9</code> are one route), the query string is left out</td></tr>
<tr><td>test run</td><td>same runner; a run with the same number of tests comes first</td></tr>
<tr><td>job, script</td><td>same calling file and name, numbers and quoted values blanked</td></tr>
<tr><td>browser page</td><td>same URL without the query, ids in the path blanked</td></tr>
</table>
<p>When no earlier run passed, Glint uses the first passing run after the failed one and says so. Agents ask with <code>glint_runs diff=&lt;run&gt;</code>; the API is <code>GET /v1/runs/diff?run=&lt;id&gt;</code>.</p>
<h3>Findings</h3>
<p>At the end of Problems, folded, <b>findings</b> are things worth a look although nothing failed, from the last 7 days: the same <code>SELECT</code> run 10 times or more in one run with different values (N+1), a statement at least 5 times slower than its usual time and over 250 ms, a request or test run at least 3 times slower than its recent median and 500 ms longer, and a test or request that went from passing to failing and back twice with no code change in between. Thresholds are cautious, and findings never reach the status line. Agents ask with <code>glint_problems kind=findings</code>; the API is <code>GET /v1/findings?project=&lt;name&gt;</code>.</p>
"""))
    s.append(("d-expect", "glint expect", f"""
<h2>Checks with glint expect</h2>
<p>Markers you placed with <code>glint()</code> become a test. <code>glint expect</code> waits until events match each expectation, in order, and fails as soon as a program errors. It prints which event satisfied each line.</p>
{cmd("""glint expect 'label:cart payload.value.total>0' 'kind:sql.query text:"insert into orders"' \\
             'label:"order saved" payload.value.paid=true' -- ./checkout.sh 7""")}
<table class="ref">
<tr><td><code>label:X</code></td><td>the event's label, also one set afterwards with <code>.label()</code></td></tr>
<tr><td><code>kind:sql.query</code>, <code>kind:sql.*</code></td><td>the kind, or a prefix</td></tr>
<tr><td><code>text:refund</code></td><td>the payload contains it, in any case</td></tr>
<tr><td><code>payload.value.total&gt;0</code></td><td>a dot path compared with <code>= != &gt; &gt;= &lt; &lt;=</code>; <code>true</code>, <code>null</code> and numbers are JSON</td></tr>
<tr><td><code>has:payload.value.email</code></td><td>present and not null</td></tr>
<tr><td><code>count&gt;=2</code></td><td>how many matching events are needed</td></tr>
</table>
<p>It exits with 0 when everything matched, 1 when something did not, and 2 when it could not check. Without <code>-- command</code> it also looks at the last 30 seconds and waits while you click through the app (<code>--timeout</code>). Other flags: <code>--unordered</code>, <code>--allow-errors</code>, <code>-p project</code>. Agents run the same check through the MCP tool <code>glint_wait_for</code> with <code>expect</code>.</p>
"""))
    s.append(("d-agents", "Coding agents", f"""
<h2>Coding agents</h2>
<p><code>glint install</code> registers Glint's MCP server with the agents it finds. Claude Code, Codex, Gemini CLI, Cursor and GitHub Copilot also get hooks, so their sessions show up here next to your program and Glint can tell them things. This list describes Claude Code; the others follow it:</p>
<ul>
<li>At session start it learns that Glint records this project, that <code>glint()</code> needs no import, and which failures happened in the last day. When glintd is not running it still learns all that, plus that Glint is off and how to start it.</li>
<li>At session start it also hears today's findings (an N+1 query, a slow query, a run much slower than usual, a flaky test), and, when its config has no Glint MCP server, that the Glint tools are missing in this session and the command that adds them.</li>
<li>When the same shell command that failed earlier runs clean, it hears once that the failure did not happen again, so it knows the fix held without asking. When it edits a file that 8 or more files use and no test mentions, it hears that too, with <code>glint_callers</code> to see who uses it.</li>
<li>With each of your prompts it gets the failures that are new since the previous one, identical ones as one line that says how many times. When you write "it's broken", it already has <code>TypeError … cart.js:11</code>.</li>
<li>After each shell command it runs, it hears what failed in your programs while that command ran, with file and line, and which tool tells more. A check that prints only "HTTP 500" no longer hides the <code>TypeError</code> behind it.</li>
<li>After a test command that passed, failures inside it (a mock answering 500, a stub that throws on purpose) are expected in tests. It hears one short line only when a signature is new, that is when no earlier passing test run had it: "Tests passed, but 1 new failure inside: …". Nothing when nothing is new, and at most once per signature per session.</li>
<li>When it wants to finish a turn during which your programs failed, it is sent back once to fix them or explain why they are expected; failures expected in a passing test run do not count. A failure in a file it edited afterwards is left out once a later run of the same program passed; until then it is listed as possibly fixed.</li>
</ul>
<p>Codex, Gemini CLI, Cursor and GitHub Copilot run the same command, <code>glint hook --agent codex</code> (or <code>gemini</code>, <code>cursor</code>, <code>copilot</code>), which answers in each one's format. Copilot (VS Code agent mode and the Copilot CLI) reads its hooks from <code>~/.copilot/hooks/</code> and takes the failure report as additional context, like Claude Code. Codex runs a new hook only after you trust it: open <code>/hooks</code> in Codex once after setup. Codex gives a command's output but no exit code, so the blind spot line comes only for failing tests, and it hears about a file when it edits it, not when it reads it. Cursor cannot add anything to your prompt, so the failures since the previous prompt wait for its next shell command or the end of its turn. Cursor also runs Claude Code's hooks; when Glint's Cursor hook is set up, the Claude Code one leaves Cursor's events to it.</p>
<p>All of these count only failures from the agent's own checkout: when two agents work in two worktrees of one repository, neither hears about the other's.</p>
<p>Both can be turned off in Settings. A session is not a program run: it is listed in the Agents view, under its project, with what Glint showed it. A tool call of the agent's that failed (a <code>Bash</code> command that exited 1) is its own business: it never counts as a failure of your program.</p>
<p>The tools read the project the agent works in, and every answer starts with the project it covers. <code>glint mcp</code> (Codex) sends its folder's project; Claude Code, VS Code and Cursor report their workspace folder when Glint asks. For another client, add <code>?project=shop</code> to the server's URL or pass <code>project</code> to a tool. When Glint cannot tell and several projects have events, the answer lists them instead of mixing them; <code>project="*"</code> reads all.</p>
<table class="ref">
<tr><td><code>glint_last_error</code></td><td>the newest failure of a program with its stack and values, and how often that problem happened</td></tr>
<tr><td><code>glint_problems</code></td><td>failures grouped by signature: what keeps failing, how often, in how many runs; with <code>kind=findings</code>, N+1 queries, slow SQL, slower runs and flaky tests</td></tr>
<tr><td><code>glint_events</code>, <code>glint_runs</code></td><td>filter events, or read one in full with <code>id</code>; list recent program runs with their kind; with <code>diff</code>, compare a failed run with the last passing run of the same thing</td></tr>
<tr><td><code>glint_wait_for</code></td><td>the matching event of the last 10 seconds, or the next one to arrive after an edit; with <code>expect</code>, check that markers arrived with the right values and nothing failed</td></tr>
<tr><td><code>glint_callers</code></td><td>who calls a function and what it calls, with the failures seen in each</td></tr>
<tr><td><code>glint_fragile</code></td><td>the project's files most likely to break next, and why; with <code>tree</code>, the folder tree with them marked</td></tr>
<tr><td><code>glint_pauses</code></td><td>list programs stopped at <code>pause()</code>, and answer one with <code>id</code></td></tr>
<tr><td><code>glint_show</code></td><td>show you markdown or a diagram, leave a note on an event (<code>id</code>, <code>note</code>), or start a clean view (<code>clear</code>)</td></tr>
<tr><td><code>glint_llm</code></td><td>LLM calls with tokens and cost, and eval datasets made from them (<code>action</code>: calls, candidates, add, datasets, export)</td></tr>
</table>
<h3>Fragile code</h3>
<p>Press <kbd>F</kbd> (or open <b>Code</b> in the section bar) for the files of this project most likely to break next. Glint ranks them by what failed when they ran (where a failure broke counts most, then the files on its stack, recent ones more than old ones), slow queries, how often git says they changed in 90 days, how many other files use them, and whether any test mentions them. Each row says why in words; <b>Last failure</b> opens the newest failure, the arrow opens the file in your editor. <b>Code map</b> shows the same evidence as a tree of every file in the repository: <i>high</i> where something broke, <i>medium</i> on a failing stack, with slow queries or a very high score, <i>low</i> for files that change a lot, are used widely or have no test. Click a file for its reasons, what it imports, what imports it and each function's callers and callees; every name is a link. Glint parses with tree-sitter (Rust, Python, JavaScript, TypeScript, PHP, Go, Java, Kotlin, Scala, C#, C, C++, Ruby, Swift, Elixir, Lua, Bash), re-reads only files that changed, and keeps the index in <code>~/.glint/index</code>. Glint reads the git checkout that your events point into, only on this machine; nothing is sent anywhere. Agents ask with <code>glint_fragile</code>, and when a session starts Claude Code hears the top files if one of them failed.</p>
{cmd("glint fragile")}
{cmd("glint fragile app/services/pricing.py")}
<h3>Does the agent use it?</h3>
<p>Glint keeps a log of what agents do with it: each MCP tool call (which agent, which tool, how long, how big the answer, whether it showed a failure) and each hook action (context given, stop guard fired, then fixed or explained). The log stays in Glint's database on this machine and is deleted with the events. Press <kbd>G</kbd> (or open <b>Agents</b> in the section bar): per day and project, which agents connected, their calls by tool, how many failures an agent read and how soon; then the sessions by project, each with the events it was shown and a way to open it. It opens on the shortest window (24 hours, 7 days or 30 days) with at least three agent sessions, in the project you are in unless no agent worked there; the line at the top says so, and Change picks another until you press Automatic. In a run, a failure an agent read says <code>read by Claude Code 14:02</code>; other rows say it when you open them.</p>
{cmd("glint stats --days 7")}
<p>prints the same numbers. <code>examples/agent-eval</code> has a small experiment that has Claude Code fix seeded bugs with and without Glint and compares turns, time and success.</p>
<p>To set it up by hand:</p>
{cmd("claude mcp add --scope user --transport http glint http://127.0.0.1:23600/mcp")}
{cmd("glint hook --print-config")}
{cmd("glint hook --agent codex --print-config")}
"""))
    s.append(("d-cli", "Command line", """
<h2>Command line</h2>
<table class="ref">
<tr><td><code>glint send 42 '{"a":1}' hello</code></td><td>send values; <code>--kind core.log --level warn</code>, <code>--label</code></td></tr>
<tr><td><code>npm run dev 2&gt;&amp;1 | glint pipe -l web</code></td><td>forward a program's output line by line; levels and stack traces are recognised</td></tr>
<tr><td><code>glint expect … -- command</code></td><td>a check from markers</td></tr>
<tr><td><code>eval "$(glint env)"</code></td><td>Glint in PHP, Python and Node for this terminal only, with no install; <code>--shell fish</code></td></tr>
<tr><td><code>glint run --timeout 20 -- npm start</code></td><td>run a program hidden for a while (an Electron app keeps its windows closed), stop it and everything it started, and print what failed</td></tr>
<tr><td><code>glint tail app.log</code></td><td>follow an app's own log file and send its error lines with their stacks, marked handled</td></tr>
<tr><td><code>glint junit results.xml</code></td><td>send the failing tests and a summary from JUnit XML files</td></tr>
<tr><td><code>glint install</code></td><td>set up this machine; <code>--only service,php,python,node,agents</code>, <code>--dry-run</code></td></tr>
<tr><td><code>glint doctor</code></td><td>is glintd up, does <code>glint()</code> work in each language, which agents know Glint, how big the data is</td></tr>
<tr><td><code>glint uninstall</code></td><td>undo install; your data in <code>~/.glint</code> stays</td></tr>
<tr><td><code>glint fragile</code></td><td>the files most likely to break next, with the reasons; give a file for its weak functions and failing events; <code>-p project</code>, <code>--limit</code>, <code>--json</code></td></tr>
<tr><td><code>glint stats</code></td><td>what coding agents did with Glint: agents, tool calls, failures read and how soon; <code>--days</code>, <code>-p project</code>, <code>--json</code></td></tr>
<tr><td><code>glint mcp</code>, <code>glint hook</code></td><td>MCP over stdio; the command agent hooks run</td></tr>
<tr><td><code>glint conformance -- node my-sdk.mjs</code></td><td>check an SDK for a new language against the spec</td></tr>
</table>
"""))
    s.append(("d-app", "This window", """
<h2>Using this window</h2>
<p>The top line covers every project: it says what failed and where, which program waits for you, or that all is quiet everywhere. When more than one thing needs you, it says how many and lists the rest under it; the open run's own failure always comes first. Show opens a failure in its run, Dismiss marks it seen without opening it, and a failure in another project opens there with a way back. A paused program waits until you answer: Answer shows what it asks and what it sent, then Continue, or Stop, which asks first. Twelve identical failures are one line that says "12 times"; a coding agent's own failed tool calls never show up there, and neither do failures of folders under Elsewhere unless you are looking at one. Below it, the section bar holds the project's four views. <b>Problems</b> groups its failures by signature (an exception's class and the line of your code it came from, else the message with its numbers left out), each with how often, in how many runs, when first and last seen, and Open latest. Failures recorded while a coding agent's test command passed (<code>npm test</code>, <code>pytest</code>, a file under <code>tests/</code>, exit 0) are expected in tests: they stay out of the top line and are folded below the problems, a signature no earlier passing run had marked <b>new</b>, since a test that passes while a request inside it fails may check the wrong thing. Their run says "expected in tests" in the run menu and names the test command above its events. <b>Runs</b> shows one run at a time, the newest by when its last event happened, named by what it did (<code>POST /checkout</code>); the run menu groups them into requests, jobs and workers, scripts and tests, and browser pages. <b>Code</b> ranks the files most likely to break next and shows the repository as a code map. <b>Agents</b> shows what coding agents did with Glint. Settings and these docs open from the menu at the top right (or <kbd>,</kbd> and <kbd>?</kbd>) in the same frame, named at the end of the section bar; <kbd>esc</kbd> or its close button goes back to where you were. Every place has its own address, such as <code>#/project/shop/problems</code>, so the browser's back and forward buttons and bookmarks work.</p>
<p>A project is a git repository, with all its worktrees. The project menu lists projects active this week, then older ones, each with its open problems and last activity; pin one to keep it on top, hide it, or clear it to delete its events. Folders outside any repository are under Elsewhere at the bottom, folded. Throwaway inline code run inside a repository (a heredoc piped into <code>python3 -</code>, <code>python -c</code>, <code>node -e</code>, <code>php -r</code>) is not that repository's program: its events go to <b>inline code</b> under Elsewhere; a web server that served a site and its subfolder (WordPress and its <code>wp-admin</code>) is one project. Projects with only agent sessions are in the Agents view.</p><p> Switch runs and projects with the menus at the top or with <kbd>⌘K</kbd>; next to the run's name, Previous opens the run before it of the same request or script, to compare a failing run with one that passed.</p>
<table class="ref">
<tr><td><kbd>⌘K</kbd></td><td>jump to a run, project or action; it also finds what events say, in every project, and opens a match in its run</td></tr>
<tr><td><kbd>E</kbd>, <kbd>C</kbd></td><td>show the failure on top; answer the paused program on top</td></tr>
<tr><td><kbd>A</kbd></td><td>copy the failure on top for your coding agent (class, message, frames, run and event id) from any screen; a toast confirms it</td></tr>
<tr><td><kbd>P</kbd> <kbd>R</kbd> <kbd>F</kbd> <kbd>G</kbd></td><td>Problems, Runs, Code (fragile files and the code map), Agents</td></tr>
<tr><td><kbd>/</kbd></td><td>search this run, this project or every project (the menu in the search field): words, <code>kind:sql</code>, <code>level:warn</code>. Words also match inside values: opening a match unfolds the value to it. A big value has a path field: type <code>orders[3].sku</code> to go there</td></tr>
<tr><td><kbd>j</kbd> <kbd>k</kbd>, <kbd>[</kbd> <kbd>]</kbd></td><td>move between events (the arrow keys do too), between runs</td></tr>
<tr><td><kbd>o</kbd>, <kbd>⌘C</kbd></td><td>open the focused event's file in your editor; copy the event as text</td></tr>
<tr><td><kbd>←</kbd> <kbd>→</kbd></td><td>fold or unfold what happened inside the focused event</td></tr>
<tr><td><kbd>?</kbd>, <kbd>,</kbd>, <kbd>esc</kbd></td><td>these docs, Settings, and back to the section you came from</td></tr>
</table>
<p>Click an event to open it: values as foldable JSON, the code around a failing line, the stack. Click a <code>file:line</code> to open it in your editor. In the desktop app, <kbd>⌥⌘G</kbd> shows and hides the window from anywhere, and the menu-bar spark turns red on a failure of a program, never on an agent's own tool error (its menu names the run and counts today's failures), amber when a program waits, and is struck through when glintd is not running. If glintd stops, this window says so, marks what it shows as out of date, and picks up again when glintd is back.</p>
<p>The bottom of the menu at the top right shows the version. In the desktop app, Check for updates looks right away and answers there: Up to date, Update to x.y.z and restart (one click installs it and restarts Glint), or why it could not check. In a browser tab it links to the releases page, since only the app can update itself.</p>
"""))
    s.append(("d-config", "Settings and data", """
<h2>Settings and data</h2>
<p>Open Settings with <kbd>,</kbd> or the menu at the top right. There you choose how long events are kept and how many, and whether coding agents hear about failures. The editor is decided: the one your coding agent runs in for the project, else the editor that has its folder open, else its <code>.cursor</code>, <code>.idea</code> or <code>.vscode</code> folder, else the editor running or used most recently on this Mac. Settings says which and why; Change picks another, Automatic goes back. Changes apply right away and are saved to <code>~/.glint/config.toml</code>, which you can also edit by hand. An environment variable with the same name (<code>GLINT_KEEP_DAYS</code>, <code>GLINT_EDITOR</code>, …) wins over both, and Settings shows which ones are set that way.</p>
<p>By default Glint keeps 7 days and at most 100,000 events. Every 10 minutes it deletes older ones and the database file shrinks with them. The database also stays under 500 MB: glintd checks every 10 seconds and deletes the oldest events when it is crossed. <span id="docsData"></span></p>
<p>Crashes of system tools are left out: an exception whose every frame is system code (Homebrew, <code>/usr</code>, <code>/System</code>, <code>/Library</code>, interpreter installations) is a tool crashing on its own. Turn on <b>Record crashes of system tools</b> to keep them (<code>system_crashes</code>, <code>GLINT_SYSTEM_CRASHES</code>). A script of yours that fails inside the standard library is always recorded, in your project.</p>
<p>Everything lives in <code>~/.glint</code>: the database, the settings, the SDK copies and <code>glintd.log</code>.</p>
"""))
    s.append(("d-secrets", "Secrets", """
<h2>Secrets</h2>
<p>glintd replaces passwords, tokens and keys in every event before it stores it, so they never reach the database, this window or a coding agent, which sends what it reads to a cloud model. It works the same for every SDK, OpenTelemetry and <code>glint pipe</code>. An event that had secrets says how many were replaced when you open it.</p>
<p>Three things are caught:</p>
<ul>
<li>Values under keys that look secret, at any depth: names containing <code>password</code>, <code>passwd</code>, <code>secret</code>, <code>api_key</code>, <code>authorization</code>, <code>cookie</code>, <code>private_key</code>, <code>access_key</code>, <code>credentials</code>, and names ending in <code>token</code> or <code>dsn</code>. Case, <code>_</code>, <code>-</code> and dots are ignored, so <code>X-Api-Key</code> and <code>apiKey</code> count. Header pairs and SQL bindings count too: in <code>WHERE password = ?</code> the bound value is replaced.</li>
<li>Well-known shapes anywhere in text: <code>Bearer</code> tokens, JWTs, AWS <code>AKIA</code> keys, GitHub <code>ghp_</code> and <code>github_pat_</code>, Slack <code>xox</code>, Stripe <code>sk_live_</code>, OpenAI and Anthropic <code>sk-</code>, Google <code>AIza</code>, PEM private keys, the password in <code>postgres://user:pass@host</code>, and <code>password=...</code> in log lines and SQL.</li>
<li>Payment, identity and session data: card numbers (keys such as <code>card_number</code>, <code>cvv</code>, <code>cvc</code>, and any 13 to 19 digit number in text that passes the Luhn check; a bare <code>card</code> or <code>cc</code> key only when it holds a card number), <code>ssn</code>, <code>otp</code> and <code>pin</code> as the last word of a key, <code>session</code>, <code>PHPSESSID</code>, <code>csrf</code> and <code>xsrf</code>, and <code>sig</code> or <code>signature</code> values such as <code>X-Amz-Signature=...</code>, in keys and in <code>key=value</code> text.</li>
</ul>
<p>A replaced value reads <code>[redacted]</code>; a known shape keeps its prefix, as in <code>sk-ant-…[redacted]</code>, so you can still tell which key was used. A URL keeps everything but its password.</p>
<p>Left alone on purpose: counters and sizes such as <code>token_count</code>, <code>max_tokens</code> and <code>password_length</code>, pagination cursors such as <code>next_token</code>, and ids such as <code>session_id</code>, because a debugging session follows them from event to event. Add any of them to the extra keys if you want them hidden.</p>
<p>In Settings, under Secrets, you can add key names, add regular expressions (a group named <code>s</code> hides only that part), list keys that are never hidden, or turn redaction off. The same settings are <code>redact</code>, <code>redact_keys</code>, <code>redact_patterns</code> and <code>redact_allow</code> in <code>~/.glint/config.toml</code>, or <code>GLINT_REDACT</code>, <code>GLINT_REDACT_KEYS</code> (comma separated), <code>GLINT_REDACT_PATTERNS</code> (one per line) and <code>GLINT_REDACT_ALLOW</code> in glintd's environment. Changes apply to events that arrive afterwards; stored events stay as they are.</p>
"""))
    s.append(("d-langs", "Other languages", f"""
<h2>Adding a language</h2>
<p>Any language can send events today with an HTTP POST (the HTTP tab above). A real SDK is small, because glintd does the hard parts: storage, search, projects, worktrees, the UI and MCP. An SDK needs to:</p>
<ol>
<li>Build envelopes (<code>kind</code>, <code>payload</code>, <code>origin</code> with file and line of the caller) and send them in the background, in batches, never blocking or throwing into the program.</li>
<li>Turn the language's values into JSON with types, cycles and depth limits (<code>docs/PROTOCOL.md</code> §3).</li>
<li>Implement the methods above: value, label and the rest, log, table, exception, measure with nesting, pause, send, flush.</li>
<li>Stay off in production and when <code>GLINT_ENABLED=0</code>.</li>
<li>Pass the conformance suite, which checks all of this against a real glintd:</li>
</ol>
{cmd("glint conformance -- ruby sdks/ruby/conformance.rb")}
<p>For the zero-setup global and the uncaught-error capture, each runtime has its own hook. These are the ones Glint would use:</p>
<table class="ref">
<tr><td>Ruby</td><td><code>RUBYOPT=-r…/glint.rb</code> in the shell profile loads it into every process; <code>at_exit</code> with <code>$!</code> sees uncaught exceptions.</td></tr>
<tr><td>Go</td><td>no global code injection: an import (<code>glint.V(x)</code>), with <code>defer glint.Recover()</code> for panics.</td></tr>
<tr><td>Java, Kotlin</td><td><code>JAVA_TOOL_OPTIONS=-javaagent:glint.jar</code> loads an agent into every JVM; <code>Thread.setDefaultUncaughtExceptionHandler</code> sees crashes.</td></tr>
<tr><td>.NET</td><td><code>DOTNET_STARTUP_HOOKS</code> runs code before Main; <code>AppDomain.UnhandledException</code> sees crashes.</td></tr>
<tr><td>Rust</td><td>a crate with a <code>glint!()</code> macro that knows file and line; a panic hook for crashes.</td></tr>
<tr><td>Elixir, Erlang</td><td>a Logger backend and <code>:telemetry</code> handlers, so existing logs and spans arrive with no code.</td></tr>
</table>
<p>Until then, OpenTelemetry covers these languages with no Glint code (see Any language through OpenTelemetry). <code>spec/conformance/README.md</code> has the full checklist.</p>
"""))
    s.append(("d-help", "When something is off", """
<h2>When something is off</h2>
<table class="ref">
<tr><td><code>glint()</code> is undefined</td><td>Open a new terminal: Node reads it from your shell profile. Code run with <code>php -r</code> never gets it; run it as <code>glint run -- php -r '…'</code> or use a script file. A server or worker sends nothing while the terminal does: it was running before setup (php-fpm, Apache, gunicorn, a Celery worker, <code>next dev</code>, pm2); <code>glint doctor</code> and the line above the sections name each one with the command that restarts it (<code>valet restart</code>, <code>brew services restart php@8.2</code>, <code>pm2 update</code>). In code that may run without Glint, write <code>function_exists('glint') &amp;&amp; glint($x);</code>. Run <code>glint doctor</code>.</td></tr>
<tr><td>nothing arrives</td><td>Check that glintd answers with <code>glint doctor</code>. Production mode and <code>GLINT_ENABLED=0</code> turn SDKs off.</td></tr>
<tr><td>a port is taken</td><td>An OpenTelemetry collector may own 4318. Glint then starts without that port and still takes OpenTelemetry on its own port, 23600. Change the main address in Settings.</td></tr>
<tr><td>the wrong project</td><td>Projects are named after the git repository. Set <code>GLINT_PROJECT</code>, or <code>data-project</code> on the browser tag.</td></tr>
<tr><td>start over</td><td>Delete all events in Settings, or run <code>glint uninstall</code> and delete <code>~/.glint</code>.</td></tr>
</table>
"""))
    return s


def build():
    secs = sections()
    nav = "".join(f'<a href="#{sid}">{html.escape(label)}</a>' for sid, label, _ in secs)
    body = "".join(f'<section id="{sid}">{content}</section>' for sid, _, content in secs)
    block = f"""<!-- docs:start (generated by ui/docs/build.py; edit there) -->
<section class="view docs" id="docs" aria-label="Docs" hidden>
  <div class="docs-shell">
    <nav class="docs-nav" aria-label="Documentation">
      {nav}
    </nav>
    <article class="docs-body">{body}</article>
  </div>
</section>
<!-- docs:end -->"""
    text = INDEX.read_text()
    if "<!-- docs:start" in text:
        text = re.sub(r"<!-- docs:start.*?<!-- docs:end -->", lambda _: block, text, flags=re.S)
    else:
        start = text.index('id="docs"')
        start = text.rindex("<", 0, start)
        end = text.index('<div class="toast" id="toast"')
        text = text[:start] + block + "\n" + text[end:]
    for bad in ("—", "–"):
        assert bad not in block, "no dashes in the docs (see the writing rules at the top)"
    INDEX.write_text(text)
    print(f"docs: {len(secs)} sections, {len(METHODS)} methods x {len(LANGS)} languages")


if __name__ == "__main__":
    build()
