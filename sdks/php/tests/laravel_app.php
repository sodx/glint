<?php
// Regression test for the Laravel integration's request trace, with small stand-ins for the
// application, the event dispatcher and Laravel's events (no Laravel package needed).
// Usage: php -n laravel_app.php <web|worker|prod|broken>; prints "ok" or what went wrong.
// Run by crates/glint-cli/tests/sdks.rs (laravel_sends_phases_and_components).

declare(strict_types=1);

namespace Illuminate\Foundation {
    class Application implements \ArrayAccess
    {
        /** @var list<callable> */
        public array $terminating = [];

        public function __construct(public object $events, private bool $broken = false)
        {
        }

        public function offsetExists(mixed $k): bool
        {
            return $k === 'events';
        }

        public function offsetGet(mixed $k): mixed
        {
            if ($this->broken) {
                throw new \LogicException('container is broken');
            }
            return $this->events;
        }

        public function offsetSet(mixed $k, mixed $v): void
        {
        }

        public function offsetUnset(mixed $k): void
        {
        }

        public function basePath(): string
        {
            return '/srv/shop';
        }

        public function resolved(string $id): bool
        {
            return false;
        }

        public function afterResolving(string $id, callable $fn): void
        {
        }

        public function terminating(callable $fn): void
        {
            $this->terminating[] = $fn;
        }
    }
}

namespace Illuminate\Database\Events {
    final class QueryExecuted
    {
        public array $bindings = [];
        public string $connectionName = 'sqlite';

        public function __construct(public string $sql, public float $time)
        {
        }
    }
}

namespace Illuminate\Log\Events {
    final class MessageLogged
    {
        public function __construct(public string $level, public string $message, public array $context = [])
        {
        }
    }
}

namespace Illuminate\Routing\Events {
    final class RouteMatched
    {
        public function __construct(public object $route)
        {
        }
    }
}

namespace Illuminate\Foundation\Http\Events {
    final class RequestHandled
    {
        public function __construct(public object $response)
        {
        }
    }
}

namespace Illuminate\Queue\Events {
    abstract class JobEvent
    {
        public string $connectionName = 'database';

        public function __construct(public object $job, public ?\Throwable $exception = null)
        {
        }
    }

    final class JobProcessing extends JobEvent
    {
    }

    final class JobProcessed extends JobEvent
    {
    }

    final class JobFailed extends JobEvent
    {
    }
}

namespace {
    spl_autoload_register(static function (string $class): void {
        $file = __DIR__ . '/../src/' . substr($class, 6) . '.php';
        if (strncmp($class, 'Glint\\', 6) === 0 && is_file($file)) {
            require_once $file;
        }
    });
    require_once __DIR__ . '/../src/helpers.php';

    // Code in a vendor package, in the framework and in the app, so each event has a component.
    $tmp = sys_get_temp_dir() . '/glint-laravel-' . getmypid();
    $files = [
        'vendor/laravel/framework/src/Dispatcher.php' => <<<'PHP'
<?php
final class Dispatcher
{
    /** @var array<string, list<callable>> */
    public array $listeners = [];

    public function listen(string $name, callable $fn): void
    {
        $this->listeners[$name][] = $fn;
    }

    public function forget(string $name): void
    {
        unset($this->listeners[$name]);
    }

    public function dispatch(string|object $event, array $payload = []): void
    {
        $name = is_object($event) ? get_class($event) : $event;
        foreach ($this->listeners[$name] ?? [] as $fn) {
            is_object($event) ? $fn($event) : $fn(...$payload);
        }
        foreach ($this->listeners as $pattern => $fns) {
            if (str_ends_with($pattern, '*') && $pattern !== $name && str_starts_with($name, substr($pattern, 0, -1))) {
                foreach ($fns as $fn) {
                    $fn($name, $payload);
                }
            }
        }
    }
}
PHP,
        'vendor/spatie/permissions/src/Gate.php' => <<<'PHP'
<?php
function spatie_check(Dispatcher $d): void
{
    $d->dispatch(new Illuminate\Database\Events\QueryExecuted('select * from permissions', 2.5));
    $d->dispatch(new Illuminate\Log\Events\MessageLogged('warning', 'role cache is cold'));
}
PHP,
        'app/Http/Controllers/OrderController.php' => <<<'PHP'
<?php
namespace App\Http\Controllers;

final class OrderController
{
    public function show(\Dispatcher $d): void
    {
        $d->dispatch(new \Illuminate\Database\Events\QueryExecuted('select * from orders where id = ?', 1.5));
        spatie_check($d);
    }

    public function fail(): \Throwable
    {
        return new \LogicException('order has no lines');
    }
}
PHP,
    ];
    foreach ($files as $path => $code) {
        @mkdir(dirname("$tmp/$path"), 0777, true);
        file_put_contents("$tmp/$path", $code);
        require_once "$tmp/$path";
    }

    final class Route
    {
        public function uri(): string
        {
            return 'orders/{id}';
        }

        public function getName(): ?string
        {
            return 'orders.show';
        }

        public function getActionName(): string
        {
            return 'App\Http\Controllers\OrderController@show';
        }
    }

    final class View
    {
        public function __construct(private string $name)
        {
        }

        public function name(): string
        {
            return $this->name;
        }

        public function getPath(): string
        {
            return '/srv/shop/resources/views/' . $this->name . '.blade.php';
        }
    }

    final class Response
    {
        public function getStatusCode(): int
        {
            return 200;
        }
    }

    final class Job
    {
        public function __construct(private string $name)
        {
        }

        public function resolveName(): string
        {
            return $this->name;
        }

        public function getQueue(): string
        {
            return 'default';
        }

        public function attempts(): int
        {
            return 1;
        }
    }

    /** @return list<array<string, mixed>> */
    function queued(): array
    {
        $q = new ReflectionProperty(\Glint\Transport::class, 'queue');
        $q->setAccessible(true);
        return $q->getValue();
    }

    function web(bool $on): void
    {
        $r = new ReflectionProperty(\Glint\Laravel::class, 'web');
        $r->setAccessible(true);
        $r->setValue(null, $on);
    }

    $mode = $argv[1] ?? 'web';
    putenv('GLINT_URL=http://127.0.0.1:9'); // nothing listens; held events are never sent
    putenv('GLINT_ENABLED');
    putenv('APP_ENV');
    putenv('GLINT_LARAVEL');
    \Glint\Transport::hold(); // keep what is queued, so this test can read it
    $problems = [];
    $events = new Dispatcher();
    $controller = new App\Http\Controllers\OrderController();

    if ($mode === 'web') {
        web(true);
        $_SERVER['REQUEST_METHOD'] = 'GET';
        $_SERVER['REQUEST_URI'] = '/orders/7';
        $app = new Illuminate\Foundation\Application($events);
        $mine = static function (): void {
        };
        $events->listen('Illuminate\Foundation\Http\Events\RequestHandled', $mine);
        \Glint\Laravel::attach($app);
        $events->dispatch('bootstrapped: Illuminate\Foundation\Bootstrap\BootProviders', [$app]);
        $events->dispatch(new Illuminate\Database\Events\QueryExecuted('select * from sessions', 0.5)); // the framework's own
        $events->dispatch(new Illuminate\Routing\Events\RouteMatched(new Route()));
        $controller->show($events);
        $events->dispatch(new Illuminate\Queue\Events\JobProcessing(new Job('App\Jobs\SendReceipt')));
        $events->dispatch('composing: mail.receipt', [new View('mail.receipt')]); // inside the sync job: no phase change
        $events->dispatch(new Illuminate\Queue\Events\JobProcessed(new Job('App\Jobs\SendReceipt')));
        $events->dispatch('composing: orders.show', [new View('orders.show')]);
        $events->dispatch('composing: partials.nav', [new View('partials.nav')]);
        \Glint\Laravel::report($controller->fail());
        $events->dispatch(new Illuminate\Foundation\Http\Events\RequestHandled(new Response()));
        foreach ($app->terminating as $fn) {
            $fn();
        }
        glint('while terminating');
        \Glint\Laravel::shutdown();

        $q = queued();
        $byId = array_column($q, null, 'id');
        $measures = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.measure'));
        $root = end($measures);
        $phases = array_values(array_filter($measures, static fn ($e) => ($e['parent'] ?? null) === $root['id'] && !str_starts_with($e['payload']['name'], 'job ')));
        $names = array_map(static fn ($e) => $e['payload']['name'], $phases);
        $want = ['bootstrap', 'global middleware', 'controller OrderController@show', 'render orders.show', 'send response', 'terminating'];
        if ($names !== $want) {
            $problems[] = 'phases: ' . json_encode($names);
        }
        $parentName = static fn (array $e): ?string => $byId[$e['parent'] ?? '']['payload']['name'] ?? null;
        $sql = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'sql.query'));
        $where = array_map(static fn ($e) => [$e['payload']['sql'], $e['payload']['component'] ?? null, $parentName($e)], $sql);
        $wantSql = [
            ['select * from sessions', null, 'global middleware'],
            ['select * from orders where id = ?', 'app', 'controller OrderController@show'],
            ['select * from permissions', 'package spatie/permissions', 'controller OrderController@show'],
        ];
        if ($where !== $wantSql) {
            $problems[] = 'queries: ' . json_encode($where);
        }
        $log = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.log'))[0] ?? null;
        if (($log['payload']['fields']['component'] ?? null) !== 'package spatie/permissions') {
            $problems[] = 'log component: ' . json_encode($log['payload'] ?? null);
        }
        $ex = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.exception'))[0] ?? null;
        if (($ex['payload']['context']['component'] ?? null) !== 'app' || $parentName($ex) !== 'render orders.show') {
            $problems[] = 'exception: ' . json_encode([$ex['payload']['context'] ?? null, $parentName($ex ?? [])]);
        }
        $job = array_values(array_filter($measures, static fn ($e) => str_starts_with($e['payload']['name'], 'job ')))[0] ?? null;
        if (($job['parent'] ?? null) !== $phases[2]['id'] ?? '') {
            $problems[] = 'a sync job must nest in the phase it ran in';
        }
        $value = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.value'))[0] ?? null;
        if ($parentName($value ?? []) !== 'terminating') {
            $problems[] = 'glint() while terminating went to ' . json_encode($parentName($value ?? []));
        }
        $components = $root['payload']['components'] ?? null;
        $want = [
            ['name' => 'package spatie/permissions', 'queries' => 1, 'query_ms' => 2.5, 'problems' => 1],
            ['name' => 'app', 'queries' => 1, 'query_ms' => 1.5, 'problems' => 1],
            ['name' => 'Laravel', 'queries' => 1, 'query_ms' => 0.5],
        ];
        if ($components !== $want) {
            $problems[] = 'components: ' . json_encode($components);
        }
        if (($root['payload']['name'] ?? '') !== 'GET /orders/{id} → 200 · OrderController@show') {
            $problems[] = 'root: ' . json_encode($root['payload']['name'] ?? null);
        }
        if (count($events->listeners['Illuminate\Foundation\Http\Events\RequestHandled']) !== 2 || $events->listeners['Illuminate\Foundation\Http\Events\RequestHandled'][0] !== $mine) {
            $problems[] = "the app's own listener was changed";
        }
    } elseif ($mode === 'worker') {
        web(false);
        \Glint\Laravel::attach(new Illuminate\Foundation\Application($events));
        glint('before the worker');
        $events->dispatch(new Illuminate\Queue\Events\JobProcessing(new Job('App\Jobs\SyncStock')));
        $controller->show($events);
        $events->dispatch(new Illuminate\Queue\Events\JobProcessed(new Job('App\Jobs\SyncStock')));
        $events->dispatch(new Illuminate\Queue\Events\JobProcessing(new Job('App\Jobs\SyncStock')));
        $events->dispatch(new Illuminate\Queue\Events\JobFailed(new Job('App\Jobs\SyncStock'), $controller->fail()));
        glint('after the worker');
        $q = queued();
        $roots = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.measure'));
        $names = array_map(static fn ($e) => $e['payload']['name'], $roots);
        if ($names !== ['job App\Jobs\SyncStock', 'job App\Jobs\SyncStock → failed']) {
            $problems[] = 'roots: ' . json_encode($names);
        } else {
            if ($roots[0]['run'] === $roots[1]['run'] || isset($roots[0]['parent'])) {
                $problems[] = 'each job must be a root and a run of its own';
            }
            $c0 = $roots[0]['payload']['components'] ?? null;
            if ($c0 !== [['name' => 'package spatie/permissions', 'queries' => 1, 'query_ms' => 2.5, 'problems' => 1], ['name' => 'app', 'queries' => 1, 'query_ms' => 1.5]]) {
                $problems[] = 'job components: ' . json_encode($c0);
            }
            if (($roots[1]['payload']['components'] ?? null) !== [['name' => 'app', 'queries' => 0, 'problems' => 1]]) {
                $problems[] = 'failed job components: ' . json_encode($roots[1]['payload']['components'] ?? null);
            }
        }
    } elseif ($mode === 'prod') {
        web(true);
        putenv('APP_ENV=production');
        \Glint\Laravel::attach(new Illuminate\Foundation\Application($events));
        glint('from a production app');
        if ($events->listeners !== []) {
            $problems[] = 'listeners added in production';
        }
        \Glint\Laravel::shutdown();
        if (array_filter(queued(), static fn ($e) => $e['kind'] !== 'core.value') !== []) {
            $problems[] = 'events queued in production';
        }
    } elseif ($mode === 'broken') {
        // A container that throws, and events with nothing in them, change nothing.
        web(true);
        \Glint\Laravel::attach(new Illuminate\Foundation\Application($events, true));
        \Glint\Laravel::onBooted();
        \Glint\Laravel::onView('composing: x', null);
        \Glint\Laravel::onRoute(new stdClass());
        \Glint\Laravel::onJobDone(new stdClass());
        \Glint\Laravel::onTerminating();
        \Glint\Laravel::shutdown();
    }

    foreach (array_reverse(array_keys($files)) as $path) {
        @unlink("$tmp/$path");
        for ($d = dirname("$tmp/$path"); $d !== $tmp && strlen($d) > strlen($tmp); $d = dirname($d)) {
            @rmdir($d);
        }
    }
    @rmdir($tmp);
    \Glint\Transport::release(false);
    echo $problems === [] ? "ok\n" : implode('; ', $problems) . "\n";
}
