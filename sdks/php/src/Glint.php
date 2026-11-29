<?php

namespace Glint;

use Throwable;

/**
 * Static facade. Contract: spec/conformance/README.md. Never throws into the host program
 * (except for what your own callable throws in measure()).
 *
 *     Glint::log('user signed in', ['user_id' => 7], 'warn');
 *     Glint::table($rows)->label('orders');
 */
final class Glint
{
    /** Sends each value as its own event; a Throwable becomes core.exception. Used by glint(). */
    public static function values(mixed ...$values): Entry
    {
        $ids = [];
        foreach ($values as $value) {
            try {
                if ($value instanceof Throwable) {
                    $ids[] = Transport::emit('core.exception', self::exceptionPayload($value));
                    continue;
                }
                $payload = ['value' => Encoder::encode($value)];
                $type = Encoder::typeName($value);
                if ($type !== null) {
                    $payload['type'] = $type;
                }
                $ids[] = Transport::emit('core.value', $payload);
            } catch (Throwable) {
                $ids[] = null;
            }
        }
        return new Entry($ids);
    }

    /** @param array<string, mixed> $fields */
    public static function log(mixed $message, array $fields = [], string $level = 'info'): Entry
    {
        try {
            $payload = ['message' => (string) $message];
            if ($fields !== []) {
                $payload['fields'] = Encoder::encode($fields);
            }
            return new Entry([Transport::emit('core.log', $payload, ['level' => $level])]);
        } catch (Throwable) {
            return new Entry([]);
        }
    }

    public static function table(iterable $rows, ?array $columns = null): Entry
    {
        try {
            $list = is_array($rows) ? array_values($rows) : iterator_to_array($rows, false);
            $payload = ['rows' => Encoder::encode($list)];
            if ($columns !== null) {
                $payload['columns'] = array_map('strval', $columns);
            }
            return new Entry([Transport::emit('core.table', $payload)]);
        } catch (Throwable) {
            return new Entry([]);
        }
    }

    /**
     * Stops here until someone presses Continue in Glint (or an agent answers through MCP), then
     * returns the value they gave, or null. A Stop throws GlintStop. Returns at once when Glint
     * is off or unreachable, and on CI (unless GLINT_FORCE_PAUSE is set).
     */
    public static function pause(?string $reason = null, float $timeout = 300.0): mixed
    {
        try {
            if (Transport::env('CI') && !Transport::env('GLINT_FORCE_PAUSE')) {
                return null;
            }
            $id = Transport::emit('ctl.pause', $reason === null ? new \stdClass() : ['reason' => $reason]);
            if ($id === null) {
                return null;
            }
            Transport::flush(5.0); // the pause must be stored before we ask about it
            $url = Transport::url() . '/v1/ctl/' . rawurlencode($id) . '?timeout_s=25';
            $deadline = microtime(true) + $timeout;
            while (microtime(true) < $deadline) {
                $ctx = stream_context_create(['http' => ['timeout' => 30, 'ignore_errors' => true]]);
                $body = @file_get_contents($url, false, $ctx);
                $status = 0;
                foreach ($http_response_header ?? [] as $h) {
                    if (preg_match('#^HTTP/\S+ (\d{3})#', $h, $m)) {
                        $status = (int) $m[1];
                    }
                }
                if ($status === 204) {
                    continue;
                }
                if ($status !== 200 || $body === false) {
                    return null; // unknown pause (glintd restarted) or Glint went away: carry on
                }
                $answer = json_decode($body, true);
                if (($answer['action'] ?? null) === 'stop') {
                    throw new GlintStop('stopped from Glint');
                }
                return $answer['value'] ?? null;
            }
        } catch (GlintStop $stop) {
            throw $stop;
        } catch (Throwable) {
            // a debugging aid never breaks the program
        }
        return null;
    }

    public static function exception(Throwable $e): Entry
    {
        try {
            return new Entry([Transport::emit('core.exception', self::exceptionPayload($e))]);
        } catch (Throwable) {
            return new Entry([]);
        }
    }

    /**
     * Runs $fn, sends core.measure with its wall time, and returns its result. Exceptions from $fn
     * still reach the caller; the measurement is sent first.
     */
    public static function measure(string $name, callable $fn): mixed
    {
        $start = hrtime(true);
        // The id is chosen up front so that what $fn sends can name the measure as its parent.
        $id = Transport::newId();
        try {
            return $id === null ? $fn() : Transport::within($id, $fn);
        } finally {
            try {
                Transport::emit('core.measure', [
                    'name' => $name,
                    'duration_ms' => round((hrtime(true) - $start) / 1e6, 3),
                ], [], $id);
            } catch (Throwable) {
                // Measuring must not change what the caller sees.
            }
        }
    }

    /** Any kind, sent unchanged (the payload and meta are still encoded). */
    public static function send(string $kind, mixed $payload, array $meta = []): Entry
    {
        try {
            $p = Encoder::encode($payload);
            if ($p === []) {
                $p = new \stdClass();
            }
            return new Entry([Transport::emit($kind, $p, $meta === [] ? [] : Encoder::encode($meta))]);
        } catch (Throwable) {
            return new Entry([]);
        }
    }

    /** Sends queued events now, blocking for at most about $timeout seconds. */
    public static function flush(float $timeout = 2.0): void
    {
        Transport::flush($timeout);
    }

    /**
     * Overrides the environment. Null leaves a setting as it is.
     * $enabled = false turns the SDK off; $url is the Glint server base URL.
     */
    public static function configure(?string $url = null, ?bool $enabled = null, ?string $project = null): void
    {
        try {
            Transport::configure($url, $enabled, $project);
        } catch (Throwable) {
            // Configuration problems must not reach the host program.
        }
    }

    /**
     * The core.exception payload of $e (for framework integrations that add request context).
     *
     * @internal
     * @return array<string, mixed>
     */
    public static function exceptionData(Throwable $e): array
    {
        return self::exceptionPayload($e);
    }

    private const SECRET = '/pass|pwd|secret|token|api_?key|auth(?!ors?(?![a-z]))|cookie|session|credential|private|dsn|csrf|xsrf/i';

    /**
     * Arguments of one traced call as {name: short repr}, within $budget bytes (shared, reduced).
     *
     * @param array<string, mixed> $t
     * @return array<string, string>|null
     */
    private static function frameVars(array $t, int &$budget): ?array
    {
        try {
            $args = $t['args'] ?? null;
            if (!is_array($args) || $args === []) {
                return null;
            }
            $names = [];
            try {
                $r = isset($t['class']) ? new \ReflectionMethod($t['class'], $t['function']) : new \ReflectionFunction($t['function']);
                foreach ($r->getParameters() as $p) {
                    $names[] = '$' . $p->getName();
                }
            } catch (\Throwable) {
            }
            $out = [];
            foreach (array_values($args) as $i => $v) {
                $n = $names[$i] ?? ('$' . $i);
                $repr = preg_match(self::SECRET, $n) ? '[redacted]' : self::short($v);
                $cost = strlen($n) + strlen($repr) + 2;
                if ($cost > $budget) {
                    break;
                }
                $out[$n] = $repr;
                $budget -= $cost;
            }
            return $out === [] ? null : $out;
        } catch (\Throwable) {
            return null;
        }
    }

    private static function short(mixed $v, int $depth = 0): string
    {
        if ($v === null) {
            $r = 'null';
        } elseif (is_bool($v)) {
            $r = $v ? 'true' : 'false';
        } elseif (is_int($v) || is_float($v)) {
            $r = (string) $v;
        } elseif (is_string($v)) {
            $r = "'" . substr($v, 0, 160) . "'";
        } elseif (is_array($v)) {
            $parts = [];
            foreach (array_slice($v, 0, 8, true) as $k => $x) {
                $val = is_string($k) && preg_match(self::SECRET, $k) ? '[redacted]' : ($depth < 1 ? self::short($x, $depth + 1) : '…');
                $parts[] = (is_string($k) ? "'{$k}' => " : '') . $val;
            }
            $r = '[' . implode(', ', $parts) . (count($v) > 8 ? ', …' : '') . ']';
        } elseif (is_object($v)) {
            $parts = [];
            if ($depth < 1) {
                foreach (array_slice(get_object_vars($v), 0, 6, true) as $k => $x) {
                    $parts[] = $k . '=' . (preg_match(self::SECRET, (string) $k) ? '[redacted]' : self::short($x, $depth + 1));
                }
            }
            $r = (new \ReflectionClass($v))->getShortName() . '(' . implode(', ', $parts) . ')';
        } else {
            $r = get_debug_type($v);
        }
        return strlen($r) <= 160 ? $r : substr($r, 0, 159) . '…';
    }

    /** @return array<string, mixed> */
    private static function exceptionPayload(Throwable $e, int $depth = 0): array
    {
        $trace = $e->getTrace();

        // Locations: where the throw happened, then where each traced call was made.
        // Enclosing function of each location: the thrower, then each caller in turn.
        $locations = [[$e->getFile(), $e->getLine()]];
        $enclosing = [];
        foreach ($trace as $t) {
            $locations[] = [$t['file'] ?? null, $t['line'] ?? null];
            $enclosing[] = [$t['function'] ?? null, $t['class'] ?? null];
        }
        $enclosing[] = [null, null];

        $frames = [];
        foreach ($locations as $k => [$file, $line]) {
            [$fn, $class] = $enclosing[$k];
            $frame = [
                'vendor' => is_string($file) && str_contains($file, '/vendor/'),
            ];
            if (is_string($file)) {
                $frame['file'] = $file;
            }
            if (is_int($line)) {
                $frame['line'] = $line;
            }
            if (is_string($fn)) {
                $frame['fn'] = $fn;
            }
            if (is_string($class)) {
                $frame['class'] = $class;
            }
            $frames[] = $frame;
        }

        // The innermost two frames of the program's own code carry their arguments as `vars`
        // (PHP keeps no locals; arguments need zend.exception_ignore_args=0, which the global
        // prepend sets).
        $budget = 300;
        $seen = 0;
        foreach ($frames as $k => $f) {
            if ($seen >= 2 || !isset($trace[$k])) {
                break;
            }
            if ($f['vendor'] || !isset($f['file'])) {
                continue;
            }
            $seen++;
            $vars = self::frameVars($trace[$k], $budget);
            if ($vars !== null) {
                $frames[$k]['vars'] = $vars;
            }
        }

        $payload = [
            'class' => get_class($e),
            'message' => $e->getMessage(),
            'frames' => $frames,
        ];
        $previous = $e->getPrevious();
        if ($previous !== null && $depth < 5) {
            $payload['cause'] = self::exceptionPayload($previous, $depth + 1);
        }
        if ($depth === 0 && self::$context !== null) {
            try {
                $extra = (self::$context)($e);
                if (is_array($extra) && $extra !== []) {
                    $payload['context'] = $extra;
                }
            } catch (Throwable) {
            }
        }
        return $payload;
    }

    /** @var (callable(Throwable): array<string, mixed>)|null what a framework adds to every exception */
    private static $context = null;

    /**
     * Framework integrations: a function whose array is added to every exception as `context`
     * (WordPress: the hook that was running and the plugin that ran it).
     *
     * @internal
     */
    public static function contextProvider(?callable $f): void
    {
        self::$context = $f;
    }
}
