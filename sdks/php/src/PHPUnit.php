<?php

declare(strict_types=1);

namespace Glint;

use Throwable;

/**
 * PHPUnit 10 and later (and Pest, which runs on it), with no extension in phpunit.xml: the global
 * prepend file calls watch() when the script is phpunit or pest, and when PHPUnit is done (it
 * exits; shutdown functions still run) Glint reads the results PHPUnit kept: every failing test
 * becomes a core.exception labelled "test failed" with `payload.test` (name, file and line of the
 * failing assertion, expected and actual of a failed comparison), and one root core.measure,
 * "phpunit: 2 failed, 41 passed in 3.2 s", holds the counts. Passing tests are not sent one by one.
 * PHPUnit 9 keeps no such results: use `glint run -- vendor/bin/phpunit`, which reads its output.
 */
final class PHPUnit
{
    private static bool $watching = false;

    public static function watch(): void
    {
        if (self::$watching) {
            return;
        }
        self::$watching = true;
        register_shutdown_function(static function (): void {
            try {
                self::report();
            } catch (Throwable) {
                // a debugging aid never changes what the run does
            }
        });
    }

    /** Whether this PHP process is a test runner's main script. */
    public static function isRunner(): bool
    {
        if (PHP_SAPI !== 'cli') {
            return false;
        }
        $script = (string) ($_SERVER['argv'][0] ?? '');
        return (bool) preg_match('~(^|[/\\\\])(phpunit|pest)(\.php|\.phar)?$~', $script);
    }

    public static function report(): void
    {
        $facade = 'PHPUnit\\TestRunner\\TestResult\\Facade';
        if (!class_exists($facade, false) || !method_exists($facade, 'result')) {
            return;
        }
        $result = $facade::result();
        $runner = str_contains((string) ($_SERVER['argv'][0] ?? ''), 'pest') ? 'pest' : 'phpunit';
        $failed = self::events($result, 'testFailedEvents');
        $errored = self::events($result, 'testErroredEvents');
        foreach ($failed as $e) {
            self::failure($runner, $e);
        }
        foreach ($errored as $e) {
            self::failure($runner, $e);
        }
        $skipped = count(self::events($result, 'testSkippedEvents')) + count(self::events($result, 'testMarkedIncompleteEvents'));
        $run = method_exists($result, 'numberOfTestsRun') ? (int) $result->numberOfTestsRun() : 0;
        $counts = [
            'failed' => count($failed),
            'errors' => count($errored),
            'passed' => max(0, $run - count($failed) - count($errored) - $skipped),
            'skipped' => $skipped,
        ];
        $seconds = microtime(true) - (float) ($_SERVER['REQUEST_TIME_FLOAT'] ?? microtime(true));
        $parts = [];
        foreach ($counts as $k => $n) {
            if ($n > 0) {
                $parts[] = "$n $k";
            }
        }
        $name = sprintf('%s: %s in %.1f s', $runner, $parts === [] ? 'no tests' : implode(', ', $parts), $seconds);
        Transport::emitAt('core.measure', ['name' => $name, 'duration_ms' => round($seconds * 1000, 3), 'test' => ['runner' => $runner] + $counts], [], []);
        Transport::flush(2.0);
    }

    /** @return list<object> */
    private static function events(object $result, string $method): array
    {
        if (!method_exists($result, $method)) {
            return [];
        }
        $out = [];
        foreach ((array) $result->{$method}() as $v) {
            // grouped by test id in some versions
            if (is_array($v)) {
                foreach ($v as $x) {
                    $out[] = $x;
                }
            } elseif (is_object($v)) {
                $out[] = $v;
            }
        }
        return $out;
    }

    /**
     * Expected and actual from an assertion message, when it says them: a PHPUnit diff
     * (`--- Expected` / `+++ Actual`), "Failed asserting that 2 is identical to 3.", "… matches
     * expected 3.", "… is equal to 3.", "false is true", or a Mockery count.
     *
     * @return array{expected?: string, actual?: string}
     */
    public static function compared(string $message): array
    {
        try {
            $diff = strpos($message, "--- Expected");
            if ($diff !== false && strpos($message, "+++ Actual", $diff) !== false) {
                $exp = $act = [];
                foreach (preg_split('/\R/', substr($message, $diff)) ?: [] as $l) {
                    if (str_starts_with($l, '---') || str_starts_with($l, '+++') || str_starts_with($l, '@@')) {
                        continue;
                    }
                    if (str_starts_with($l, '-')) {
                        $exp[] = substr($l, 1);
                    } elseif (str_starts_with($l, '+')) {
                        $act[] = substr($l, 1);
                    }
                }
                if ($exp !== [] || $act !== []) {
                    return ['expected' => mb_substr(implode("\n", $exp), 0, 2000), 'actual' => mb_substr(implode("\n", $act), 0, 2000)];
                }
            }
            $first = trim((string) strtok($message, "\n"));
            $patterns = [
                '/^Failed asserting that (.+) (?:is identical to|is equal to|matches expected|is identical to an object of class) (.+?)\.?$/s',
                '/^Failed asserting that (.+) is (true|false|null)\.?$/s',
            ];
            foreach ($patterns as $re) {
                if (preg_match($re, $first, $m) === 1) {
                    return ['expected' => mb_substr($m[2], 0, 2000), 'actual' => mb_substr($m[1], 0, 2000)];
                }
            }
            if (preg_match('/should be called\s+(.+?)\s+but called\s+(.+?)\.?$/s', $first, $m) === 1) {
                return ['expected' => 'called ' . $m[1], 'actual' => 'called ' . $m[2]];
            }
        } catch (Throwable) {
        }
        return [];
    }

    private static function failure(string $runner, object $event): void
    {
        try {
            $test = method_exists($event, 'test') ? $event->test() : null;
            $t = $event->throwable();
            $file = $test !== null && method_exists($test, 'file') ? (string) $test->file() : null;
            $name = $test === null ? 'test' : (method_exists($test, 'nameWithClass') ? $test->nameWithClass() : (method_exists($test, 'id') ? $test->id() : $test->name()));
            $frames = [];
            foreach (preg_split('/\R/', (string) $t->stackTrace()) ?: [] as $line) {
                if (preg_match('/^(.+):(\d+)$/', trim($line), $m)) {
                    $frames[] = ['file' => $m[1], 'line' => (int) $m[2]] + (str_contains($m[1], '/vendor/') ? ['vendor' => true] : []);
                }
            }
            $info = ['name' => $name, 'runner' => $runner];
            if ($file !== null && $file !== '') {
                $info['file'] = $file;
                $info['line'] = method_exists($test, 'line') ? (int) $test->line() : null;
                foreach ($frames as $f) {
                    if ($f['file'] === $file) {
                        $info['line'] = $f['line']; // the failing assertion
                        break;
                    }
                }
            }
            $cmp = method_exists($event, 'hasComparisonFailure') && $event->hasComparisonFailure() ? $event->comparisonFailure() : null;
            if ($cmp !== null) {
                $info['expected'] = (string) $cmp->expected();
                $info['actual'] = (string) $cmp->actual();
            } else {
                // assertSame on numbers, Pest's expect()->toBe(), Mockery expectations: PHPUnit
                // keeps the two values only in the message.
                $info += self::compared((string) $t->message());
            }
            $class = $t->className();
            $payload = [
                'class' => $class === 'PHPUnit\\Framework\\ExpectationFailedException' ? 'AssertionError' : $class,
                'message' => mb_substr(trim((string) $t->message()), 0, 4000),
                'frames' => $frames,
                'test' => array_filter($info, static fn ($v) => $v !== null),
            ];
            $site = null;
            foreach ($frames as $f) {
                if (!isset($f['vendor'])) {
                    $site = ['file' => $f['file'], 'line' => $f['line']];
                    break;
                }
            }
            Transport::emitAt('core.exception', $payload, ['level' => 'error', 'label' => 'test failed'], $site);
        } catch (Throwable) {
        }
    }
}
