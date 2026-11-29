<?php

declare(strict_types=1);

namespace Glint;

use Throwable;

/**
 * The request trace of a framework integration (docs/design/request-trace.md): the phases of one
 * request as measures under its root, and per component (a vendor package, the app, the
 * framework) its queries, query time and problems, for the root's `components`.
 *
 * phase() costs an id and two array operations: no stack walk. Stack walks happen only in
 * componentOf(), for events that are sent anyway (queries, errors, logs).
 */
final class Trace
{
    /** @var list<array{0: string, 1: float, 2: string}> phases so far: label, start, event id */
    private array $marks = [];
    /** @var array<string, array{queries: int, ms: float, problems: int}> */
    private array $by = [];

    /**
     * @param string $root the root measure's id, the phases' parent
     * @param string $framework what events with no component count as ("Laravel")
     */
    public function __construct(private string $root, private string $framework)
    {
    }

    /**
     * Ends the running phase and starts $label at $at (now by default): what is sent next names
     * it as its parent. Does nothing while something opened inside the running phase is still
     * open (a measure, a sync job): that stays where it is.
     */
    public function phase(string $label, ?float $at = null): void
    {
        try {
            $last = $this->marks[count($this->marks) - 1] ?? null;
            if (Transport::current() !== ($last[2] ?? $this->root)) {
                return;
            }
            $id = Transport::newId();
            if ($id === null) {
                return;
            }
            if ($last !== null) {
                Transport::leave($last[2]);
            }
            $this->marks[] = [$label, $at ?? microtime(true), $id];
            Transport::enter($id);
        } catch (Throwable) {
        }
    }

    /** The running phase's label, or null before the first. */
    public function current(): ?string
    {
        return $this->marks[count($this->marks) - 1][0] ?? null;
    }

    public function tally(?string $component, int $queries, float $ms, int $problems): void
    {
        $c = $component ?? $this->framework;
        $row = $this->by[$c] ?? ['queries' => 0, 'ms' => 0.0, 'problems' => 0];
        $row['queries'] += $queries;
        $row['ms'] += $ms;
        $row['problems'] += $problems;
        $this->by[$c] = $row;
    }

    /**
     * Ends the last phase and sends every phase as a measure, with the id its events already
     * name as parent. Call it while the root is the innermost scope, before sending the root.
     */
    public function finish(float $end): void
    {
        try {
            if ($this->marks === []) {
                return;
            }
            Transport::leave($this->marks[count($this->marks) - 1][2]);
            foreach ($this->marks as $i => [$label, $at, $id]) {
                $until = $this->marks[$i + 1][1] ?? $end;
                Transport::emit('core.measure', ['name' => $label, 'duration_ms' => round(max(0.0, $until - $at) * 1000, 2)], [], $id);
            }
            $this->marks = [];
        } catch (Throwable) {
        }
    }

    /**
     * Up to 8 components, busiest first: {name, queries, query_ms?, problems?}.
     *
     * @return list<array<string, mixed>>
     */
    public function components(): array
    {
        $by = $this->by;
        uasort($by, static fn ($a, $b) => [$b['queries'], $b['problems'], $b['ms']] <=> [$a['queries'], $a['problems'], $a['ms']]);
        $rows = [];
        foreach (array_slice($by, 0, 8, true) as $name => $c) {
            $rows[] = array_filter(['name' => (string) $name, 'queries' => $c['queries'], 'query_ms' => round($c['ms'], 1) ?: null, 'problems' => $c['problems'] ?: null], static fn ($v) => $v !== null);
        }
        return $rows;
    }

    /**
     * Whose code: for files innermost first, the first one that is not the framework's.
     * "package vendor/name" for a vendor package not in $framework, "app" for the project's own
     * code, null when every file is the framework's (or Glint's).
     *
     * @param iterable<string> $files
     * @param list<string> $framework vendor packages that are the framework: "symfony/" (a whole
     *        vendor) or "laravel/framework"
     * @param list<string> $generated path parts of the framework's generated code, skipped too
     */
    public static function componentOf(iterable $files, array $framework, array $generated = []): ?string
    {
        self::$script ??= (string) realpath((string) ($_SERVER['SCRIPT_FILENAME'] ?? ''));
        foreach ($files as $file) {
            if ($file === '' || str_starts_with($file, __DIR__ . '/') || $file === self::$script) {
                continue;
            }
            if (str_contains($file, '/vendor/')) {
                if (!preg_match('#/vendor/([^/]+)/([^/]+)/#', $file, $m)) {
                    continue; // vendor/autoload_runtime.php and friends: Composer's, not a package
                }
                $package = $m[1] . '/' . $m[2];
                if ($package === 'glint/glint' || self::isFramework($package, $framework)) {
                    continue;
                }
                return 'package ' . $package;
            }
            // The front controller every request starts in is not the app's doing.
            foreach (self::ENTRY as $entry) {
                if (str_ends_with($file, $entry)) {
                    continue 2;
                }
            }
            foreach ($generated as $part) {
                if (str_contains($file, $part)) {
                    continue 2;
                }
            }
            return 'app';
        }
        return null;
    }

    /** Front controllers and console entry points. */
    private const ENTRY = ['/public/index.php', '/artisan', '/server.php', '/bin/console'];
    private static ?string $script = null;

    /** @param list<string> $framework */
    private static function isFramework(string $package, array $framework): bool
    {
        foreach ($framework as $p) {
            if ($package === $p || (str_ends_with($p, '/') && str_starts_with($package, $p))) {
                return true;
            }
        }
        return false;
    }

    /**
     * The files of $e's frames, innermost first.
     *
     * @return list<string>
     */
    public static function filesOf(Throwable $e): array
    {
        $files = [$e->getFile()];
        foreach ($e->getTrace() as $f) {
            $files[] = (string) ($f['file'] ?? '');
        }
        return $files;
    }
}
