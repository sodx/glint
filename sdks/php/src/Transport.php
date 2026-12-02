<?php

namespace Glint;

use Throwable;

/**
 * Queue, delivery and call-site capture. Internal: use the Glint facade.
 *
 * PHP has no threads, so everything runs on the caller's thread. Events go into one in-memory
 * queue, which is sent when it reaches BATCH events, when FLUSH_INTERVAL has passed since the last
 * send (checked on each call), and at shutdown. One queue means events arrive in call order.
 */
final class Transport
{
    public const SDK = 'glint-php/0.4.0';

    private const DEFAULT_URL = 'http://127.0.0.1:23600';
    private const CONTAINER_URL = 'http://host.docker.internal:23600';
    private const BATCH = 100;
    private const MAX_QUEUE = 10000;
    private const FLUSH_INTERVAL = 0.1;
    /** glintd is on this machine: it connects in a millisecond or not at all. */
    private const CONNECT_MS = 100;
    /** A stalled glintd (connects, never answers) costs a request at most this. */
    private const TIMEOUT_MS = 500;
    private const RETRY_AFTER = 5.0;
    private const SRC_DIR = __DIR__ . DIRECTORY_SEPARATOR;
    private const JSON_FLAGS = JSON_PRESERVE_ZERO_FRACTION | JSON_UNESCAPED_SLASHES
        | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE;
    private const B32 = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

    private static ?bool $enabled = null;
    private static string $url = self::DEFAULT_URL;
    private static ?string $project = null;
    /** GLINT_PATH_MAP: "container:host" pairs, comma separated; glintd rewrites file paths with it. */
    private static ?string $pathMap = null;
    private static ?string $run = null;
    /** Whether this run's first event was sent (it carries the request's trace). */
    private static bool $traced = false;
    /** @var array<int, array<string, mixed>> */
    private static array $queue = [];
    private static int $dropped = 0;
    private static float $downUntil = 0.0;
    private static float $lastFlush = 0.0;
    private static bool $shutdownRegistered = false;
    private static bool $warned = false;
    /** Queued, not sent, until release(): see hold(). */
    private static bool $held = false;

    /** Reads GLINT_* once. Later calls do nothing. */
    public static function boot(): void
    {
        if (self::$enabled !== null) {
            return;
        }
        $url = self::env('GLINT_URL');
        if ($url !== null && $url !== '') {
            self::$url = $url;
        } elseif (self::inContainer()) {
            // 127.0.0.1 is the container itself; Docker names the host machine like this.
            self::$url = self::CONTAINER_URL;
        }
        $map = self::env('GLINT_PATH_MAP');
        self::$pathMap = ($map !== null && $map !== '') ? $map : null;
        $project = self::env('GLINT_PROJECT');
        self::$project = ($project !== null && $project !== '') ? $project : null;
        self::$enabled = self::enabledFromEnv();
    }

    public static function configure(?string $url, ?bool $enabled, ?string $project): void
    {
        self::boot();
        if ($url !== null && $url !== '') {
            self::$url = $url;
        }
        if ($enabled !== null) {
            self::$enabled = $enabled;
        }
        if ($project !== null) {
            self::$project = $project !== '' ? $project : null;
        }
    }

    /**
     * Queue events without sending them until release(). The WordPress integration holds from the
     * start of a request until WordPress has said whether this is a development site; on any
     * other site the queue is thrown away and nothing ever leaves the process.
     */
    public static function hold(): void
    {
        self::$held = true;
    }

    public static function release(bool $send): void
    {
        self::$held = false;
        if (!$send) {
            self::$queue = [];
            self::$dropped = 0;
        }
    }

    /** glintd's base URL, without a trailing slash. */
    public static function url(): string
    {
        self::boot();
        return rtrim(self::$url, '/');
    }

    public static function env(string $key): ?string
    {
        $v = getenv($key);
        if ($v === false) {
            $v = $_ENV[$key] ?? $_SERVER[$key] ?? null;
        }
        return $v === null ? null : (string) $v;
    }

    /** Queues one envelope and returns its id, or null when disabled or on any internal failure. */
    /**
     * Ids of the measures being run, innermost last: what is sent inside Glint::measure() names
     * the innermost one as its parent, so a request reads as a call tree.
     *
     * @var list<string>
     */
    private static array $scopes = [];

    /**
     * Framework integrations: everything sent from now on names $id as its parent (the request or
     * job being handled), until popScope(). Pairs must nest.
     */
    public static function pushScope(string $id): void
    {
        self::$scopes[] = $id;
    }

    public static function popScope(): void
    {
        array_pop(self::$scopes);
    }

    /**
     * Framework integrations: the run new events belong to (a queue worker starts one per job).
     * Returns the previous run so it can be put back; null starts a fresh one on the next event.
     */
    public static function setRun(?string $run): ?string
    {
        $previous = self::$run;
        self::$run = $run;
        self::$traced = false;
        return $previous;
    }

    /** Runs $fn with $id as the parent of everything it sends. */
    public static function within(string $id, callable $fn): mixed
    {
        self::$scopes[] = $id;
        try {
            return $fn();
        } finally {
            array_pop(self::$scopes);
        }
    }

    /**
     * Framework integrations whose spans have no single callable (WordPress's phases): from now
     * on, $id is the parent of what is sent, until leave($id).
     */
    public static function enter(string $id): void
    {
        self::$scopes[] = $id;
    }

    /** Ends enter($id): drops it and anything opened inside it and not closed. */
    public static function leave(string $id): void
    {
        $at = array_search($id, self::$scopes, true);
        if ($at !== false) {
            array_splice(self::$scopes, (int) $at);
        }
    }

    /** The innermost open scope (what new events name as their parent), or null. */
    public static function current(): ?string
    {
        return self::$scopes === [] ? null : self::$scopes[count(self::$scopes) - 1];
    }

    /** A fresh event id, or null when sending is off. */
    public static function newId(): ?string
    {
        try {
            self::boot();
            return self::$enabled ? self::ulid() : null;
        } catch (\Throwable) {
            return null;
        }
    }

    /** @var array{file?: string, line?: int, fn?: string}|null where emitAt says the event comes from */
    private static ?array $at = null;

    /**
     * Like emit(), with the call site given instead of found from the stack (integrations report
     * the theme or plugin line that caused something, not their own hook).
     *
     * @param array{file?: string, line?: int, fn?: string}|null $site
     */
    public static function emitAt(string $kind, mixed $payload, array $meta = [], ?array $site = null, ?string $fixedId = null): ?string
    {
        self::$at = $site;
        try {
            return self::emit($kind, $payload, $meta, $fixedId);
        } finally {
            self::$at = null;
        }
    }

    /** Body bytes of a request kept for replay; the rest is cut and marked. */
    private const REQUEST_BODY_MAX = 65536;

    /**
     * What replaying the current HTTP request needs: its headers and body, the body capped and
     * multipart uploads left out. glintd redacts secrets in both before storing them. Null in the
     * CLI or on any failure.
     *
     * @return array<string, mixed>|null
     */
    public static function request(): ?array
    {
        if (PHP_SAPI === 'cli') {
            return null;
        }
        try {
            $headers = [];
            foreach ($_SERVER as $k => $v) {
                if (!is_string($v)) {
                    continue;
                }
                if (strncmp($k, 'HTTP_', 5) === 0) {
                    $name = substr($k, 5);
                } elseif ($k === 'CONTENT_TYPE' || $k === 'CONTENT_LENGTH') {
                    $name = $k;
                } else {
                    continue;
                }
                $name = str_replace(' ', '-', ucwords(strtolower(str_replace('_', ' ', $name))));
                if (stripos($name, 'X-Glint-') === 0) {
                    continue;
                }
                $headers[$name] = $v;
            }
            $r = ['headers' => $headers];
            $length = (int) ($_SERVER['CONTENT_LENGTH'] ?? 0);
            if (stripos((string) ($_SERVER['CONTENT_TYPE'] ?? ''), 'multipart/') === 0) {
                $r['body_skipped'] = 'multipart';
            } elseif ($length > 0) {
                $body = @file_get_contents('php://input', false, null, 0, self::REQUEST_BODY_MAX);
                if (is_string($body) && $body !== '') {
                    if (preg_match('//u', $body) === 1) {
                        $r['body'] = $body;
                    } else {
                        $r['body'] = base64_encode($body);
                        $r['body_encoding'] = 'base64';
                    }
                }
                if ($length > self::REQUEST_BODY_MAX) {
                    $r['body_truncated'] = true;
                    $r['body_bytes'] = $length;
                }
            }
            return $r;
        } catch (Throwable) {
            return null;
        }
    }

    /** The run this request replays, when glintd sent it (POST /v1/replay). */
    public static function replayOf(): ?string
    {
        return self::glintHeader('HTTP_X_GLINT_REPLAY_OF');
    }

    private static function glintHeader(string $key): ?string
    {
        if (PHP_SAPI === 'cli') {
            return null;
        }
        $v = $_SERVER[$key] ?? null;
        return is_string($v) && preg_match('/^[A-Za-z0-9._:~-]{1,100}$/', $v) === 1 ? $v : null;
    }

    /**
     * The W3C trace id of this request's `traceparent` header (a page with Glint's browser script
     * sends one with its own calls), so the request's run is linked to that page (PROTOCOL.md §7.4).
     */
    public static function trace(): ?string
    {
        if (PHP_SAPI === 'cli') {
            return null;
        }
        return self::traceOf($_SERVER['HTTP_TRACEPARENT'] ?? null);
    }

    /** `00-<trace id>-<span id>-01` → the trace id; null for anything else or the all-zero id. */
    public static function traceOf(mixed $header): ?string
    {
        if (!is_string($header) || preg_match('/^[0-9a-f]{2}-([0-9a-f]{32})-[0-9a-f]{16}-[0-9a-f]{2}$/', strtolower(trim($header)), $m) !== 1) {
            return null;
        }
        return $m[1] === str_repeat('0', 32) ? null : $m[1];
    }

    /** The run a test runner (or `glint run`) shares with the processes it starts. */
    private static function sharedRun(): ?string
    {
        $replay = self::glintHeader('HTTP_X_GLINT_RUN');
        if ($replay !== null) {
            return $replay;
        }
        $r = getenv('GLINT_RUN');
        return is_string($r) && trim($r) !== '' ? substr(trim($r), 0, 100) : null;
    }

    public static function emit(string $kind, mixed $payload, array $meta = [], ?string $fixedId = null): ?string
    {
        try {
            self::boot();
            if (!self::$enabled) {
                return null;
            }
            $id = $fixedId ?? self::ulid();
            $envelope = [
                'id' => $id,
                'ts' => self::timestamp(),
                'run' => self::$run ??= self::sharedRun() ?? 'php-' . self::ulid(),
                'kind' => $kind,
                'payload' => $payload,
                'origin' => self::origin(),
            ];
            $parent = self::$scopes === [] ? null : self::$scopes[count(self::$scopes) - 1];
            if ($parent !== null && $parent !== $id) {
                $envelope['parent'] = $parent;
            }
            // The run's first event names the trace it belongs to.
            if (!self::$traced) {
                self::$traced = true;
                $trace = self::trace();
                if ($trace !== null && !isset($meta['trace'])) {
                    $meta['trace'] = $trace;
                }
            }
            if ($meta !== []) {
                $envelope['meta'] = $meta;
            }
            if (self::$project !== null) {
                $envelope['project'] = self::$project;
            }

            if (count(self::$queue) >= self::MAX_QUEUE) {
                array_shift(self::$queue);
                self::$dropped++;
            }
            self::$queue[] = $envelope;

            if (!self::$shutdownRegistered) {
                self::$shutdownRegistered = true;
                register_shutdown_function([self::class, 'shutdown']);
            }
            if (!self::$held && (count(self::$queue) >= self::BATCH || microtime(true) - self::$lastFlush >= self::FLUSH_INTERVAL)) {
                self::flush(2.0);
            }
            return $id;
        } catch (Throwable) {
            return null;
        }
    }

    /** Sends everything queued, in batches of BATCH, within roughly $timeout seconds. */
    public static function flush(float $timeout = 2.0): void
    {
        try {
            if (self::$held) {
                return; // undecided: see hold()
            }
            self::$lastFlush = microtime(true);
            $deadline = self::$lastFlush + max(0.0, $timeout);
            while (self::$queue !== []) {
                $batch = array_splice(self::$queue, 0, self::BATCH);
                $now = microtime(true);
                if ($now < self::$downUntil || $now >= $deadline || self::downElsewhere($now)) {
                    self::$dropped += count($batch);
                    continue;
                }
                $reported = self::$dropped;
                if ($reported > 0) {
                    $batch[0]['meta'] = array_merge($batch[0]['meta'] ?? [], ['dropped' => $reported]);
                    self::$dropped = 0;
                }
                $json = json_encode(self::remote() ? self::scrub($batch) : $batch, self::JSON_FLAGS);
                if ($json === false) {
                    self::$dropped += $reported + count($batch);
                    continue;
                }
                $budget = (int) (($deadline - $now) * 1000);
                if (!self::post($json, min(self::TIMEOUT_MS, $budget))) {
                    self::$downUntil = microtime(true) + self::RETRY_AFTER;
                    self::markDown();
                    self::$dropped += $reported + count($batch);
                    self::warnOnce();
                }
            }
        } catch (Throwable) {
            // Never let delivery break the host program.
        }
    }

    /**
     * A marker file in the temp folder, shared by every PHP process on this machine: php-fpm and
     * mod_php start each request fresh, so without it every request would wait for a glintd that
     * is down or stalled. Its modification time is when glintd last failed; for RETRY_AFTER seconds
     * after that, nobody tries.
     */
    private static function marker(): string
    {
        return rtrim(sys_get_temp_dir(), DIRECTORY_SEPARATOR) . DIRECTORY_SEPARATOR . 'glint-down-' . substr(md5(self::$url), 0, 12);
    }

    private static function downElsewhere(float $now): bool
    {
        $file = self::marker();
        clearstatcache(true, $file);
        // is_file() first: a debug error handler (Symfony's) still logs a silenced warning
        $at = is_file($file) ? @filemtime($file) : false;
        if ($at === false) {
            return false;
        }
        if ($now - $at < self::RETRY_AFTER) {
            self::$downUntil = $at + self::RETRY_AFTER;
            return true;
        }
        return false;
    }

    private static function markDown(): void
    {
        @touch(self::marker());
    }

    /** One line on stderr for CLI scripts; web requests stay silent rather than flood error logs. */
    private static function warnOnce(): void
    {
        if (self::$warned || PHP_SAPI !== 'cli' || !defined('STDERR')) {
            return;
        }
        self::$warned = true;
        @fwrite(STDERR, 'glint: cannot reach ' . self::$url . "; events are dropped until it answers\n");
    }

    public static function shutdown(): void
    {
        // Events sent after this (WordPress's `shutdown` action runs after a shutdown function
        // registered this early) register another flush instead of being lost.
        self::$shutdownRegistered = false;
        try {
            if (self::finishable()) {
                // The page goes to the browser first, so a slow or stuck glintd never makes it
                // wait. Registered from here, this runs after every other shutdown function,
                // which may still print.
                register_shutdown_function([self::class, 'finishThenFlush']);
                return;
            }
            self::flush(2.0);
        } catch (Throwable) {
            // Shutdown must stay quiet.
        }
    }

    /** Under php-fpm or LiteSpeed: ends the response, then sends what is queued. */
    public static function finishThenFlush(): void
    {
        try {
            if (function_exists('fastcgi_finish_request')) {
                @fastcgi_finish_request();
            } elseif (function_exists('litespeed_finish_request')) {
                @litespeed_finish_request();
            }
            self::flush(2.0);
        } catch (Throwable) {
            // Shutdown must stay quiet.
        }
    }

    private static function finishable(): bool
    {
        return (PHP_SAPI === 'fpm-fcgi' && function_exists('fastcgi_finish_request'))
            || (PHP_SAPI === 'litespeed' && function_exists('litespeed_finish_request'));
    }

    /** Whether events go to another machine (a container's host, GLINT_URL elsewhere). */
    private static function remote(): bool
    {
        $host = strtolower((string) parse_url(self::$url, PHP_URL_HOST));
        return !($host === 'localhost' || $host === '[::1]' || $host === '::1' || str_starts_with($host, '127.'));
    }

    /**
     * Secrets replaced before events leave this machine; glintd redacts again before storing.
     * Numbers and booleans stay (token counts of an LLM call).
     */
    private static function scrub(mixed $v, int $depth = 0): mixed
    {
        if (!is_array($v) || $depth > 40) {
            return $v;
        }
        foreach ($v as $k => $x) {
            if (is_string($k) && preg_match('/pass|pwd|secret|token|api_?key|auth(?!ors?(?![a-z]))|cookie|session|credential|private|dsn|csrf|xsrf/i', $k) && !($x === null || is_bool($x) || is_int($x) || is_float($x))) {
                $v[$k] = '[redacted]';
            } else {
                $v[$k] = self::scrub($x, $depth + 1);
            }
        }
        return $v;
    }

    private static function inContainer(): bool
    {
        if (@is_file('/.dockerenv') || @is_file('/run/.containerenv')) {
            return true;
        }
        $cgroup = @file_get_contents('/proc/1/cgroup');
        return is_string($cgroup) && preg_match('/docker|kubepods|containerd|libpod/', $cgroup) === 1;
    }

    private static function enabledFromEnv(): bool
    {
        $v = strtolower(trim((string) self::env('GLINT_ENABLED')));
        if (in_array($v, ['0', 'false', 'off'], true)) {
            return false;
        }
        if (in_array($v, ['1', 'true', 'on'], true)) {
            return true;
        }
        // Off by default when any of these names production: the same names and values in every
        // SDK (spec/conformance/README.md, rule 6).
        foreach (['APP_ENV', 'ENV', 'ENVIRONMENT'] as $k) {
            if (in_array(strtolower(trim((string) self::env($k))), ['production', 'prod', 'live'], true)) {
                return false;
            }
        }
        return true;
    }

    /** One POST of a JSON array to /v1/events. False when Glint is unreachable or answers 5xx. */
    private static function post(string $json, int $timeoutMs): bool
    {
        $url = rtrim(self::$url, '/') . '/v1/events';
        $timeoutMs = max(1, $timeoutMs);

        if (function_exists('curl_init')) {
            $ch = curl_init($url);
            if ($ch === false) {
                return false;
            }
            curl_setopt_array($ch, [
                CURLOPT_POST => true,
                CURLOPT_POSTFIELDS => $json,
                CURLOPT_HTTPHEADER => ['Content-Type: application/json'],
                CURLOPT_RETURNTRANSFER => true,
                // Timeouts under a second need this on curl builds that time DNS with signals.
                CURLOPT_NOSIGNAL => true,
                CURLOPT_CONNECTTIMEOUT_MS => min(self::CONNECT_MS, $timeoutMs),
                CURLOPT_TIMEOUT_MS => $timeoutMs,
            ]);
            $body = curl_exec($ch);
            $errno = curl_errno($ch);
            $status = (int) curl_getinfo($ch, CURLINFO_RESPONSE_CODE);
            if (PHP_VERSION_ID < 80000) {
                curl_close($ch); // a no-op since PHP 8.0, deprecated in 8.5 (and its notice would print)
            }
            return $body !== false && $errno === 0 && $status < 500;
        }

        $ctx = stream_context_create([
            'http' => [
                'method' => 'POST',
                'header' => "Content-Type: application/json\r\n",
                'content' => $json,
                'timeout' => $timeoutMs / 1000,
                'ignore_errors' => true,
            ],
        ]);
        $body = @file_get_contents($url, false, $ctx);
        if ($body === false) {
            return false;
        }
        $status = 0;
        if (isset($http_response_header[0]) && preg_match('#\s(\d{3})\s#', $http_response_header[0], $m)) {
            $status = (int) $m[1];
        }
        return $status > 0 && $status < 500;
    }

    /** origin block; file/line/fn come from the first stack frame outside this SDK's src directory. */
    private static function origin(): array
    {
        $o = [
            'lang' => 'php',
            'sdk' => self::SDK,
            'runtime' => PHP_VERSION,
            'pid' => (int) getmypid(),
        ];
        $host = gethostname();
        if ($host !== false) {
            $o['host'] = $host;
        }
        $cwd = getcwd();
        if ($cwd !== false) {
            $o['cwd'] = $cwd;
        }
        if (self::$pathMap !== null) {
            $o['path_map'] = self::$pathMap;
        }
        if (self::$at !== null) { // given by emitAt(); [] means none
            return $o + array_filter(self::$at, static fn ($v) => $v !== null);
        }

        // Frame k: 'file'/'line' is where frame k's function was called; 'function' is that callee.
        // So the user's call site is the first frame outside src/, and its caller is frame k+1.
        $bt = debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS, 10);
        // The call of the global glint() helper is the user's line, wherever the helper lives
        // (this package, or the copy `glint install` prepends to every script).
        $start = null;
        foreach ($bt as $i => $frame) {
            if (($frame['function'] ?? '') === 'glint' && !isset($frame['class'])) {
                $start = $i;
                break;
            }
        }
        foreach ($bt as $i => $frame) {
            $file = $frame['file'] ?? null;
            if (!is_string($file) || ($start !== null && $i < $start)) {
                continue;
            }
            if ($i !== $start && str_starts_with($file, self::SRC_DIR)) {
                continue;
            }
            $o['file'] = $file;
            $o['line'] = (int) ($frame['line'] ?? 0);
            $caller = $bt[$i + 1] ?? null;
            if (is_array($caller) && isset($caller['function'])) {
                $prefix = isset($caller['class']) ? $caller['class'] . ($caller['type'] ?? '::') : '';
                $o['fn'] = $prefix . $caller['function'];
            }
            break;
        }
        return $o;
    }

    /** ULID: 48-bit millisecond time + 80 random bits, Crockford base32. */
    private static function ulid(): string
    {
        $ms = (int) floor(microtime(true) * 1000);
        $time = '';
        for ($i = 0; $i < 10; $i++) {
            $time = self::B32[$ms % 32] . $time;
            $ms = intdiv($ms, 32);
        }
        $rand = '';
        foreach (str_split(random_bytes(16)) as $byte) {
            $rand .= self::B32[ord($byte) % 32];
        }
        return $time . $rand;
    }

    private static function timestamp(): string
    {
        $t = microtime(true);
        $sec = (int) $t;
        $us = min(999999, (int) round(($t - $sec) * 1000000));
        return gmdate('Y-m-d\TH:i:s', $sec) . sprintf('.%06dZ', $us);
    }
}
