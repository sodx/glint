<?php
// Regression test for the Symfony integration, with small stand-ins for the kernel, container,
// event dispatcher and Messenger events (no Symfony package needed).
// Usage: php -n symfony_kernel.php <preload|dev|trace|prod|broken>; prints "ok" or what went wrong.
// Run by crates/glint-cli/tests/sdks.rs (symfony_hooks_in_only_where_it_should).

declare(strict_types=1);

namespace Symfony\Component\HttpKernel {
    interface KernelInterface
    {
    }
}

namespace Symfony\Component\Messenger\Exception {
    class HandlerFailedException extends \RuntimeException
    {
    }
}

namespace Symfony\Component\Messenger\Event {
    abstract class WorkerEvent
    {
        public function __construct(private object $envelope, private ?\Throwable $error = null)
        {
        }

        public function getEnvelope(): object
        {
            return $this->envelope;
        }

        public function getReceiverName(): string
        {
            return 'async';
        }

        public function getThrowable(): ?\Throwable
        {
            return $this->error;
        }

        public function willRetry(): bool
        {
            return false;
        }
    }

    final class WorkerMessageReceivedEvent extends WorkerEvent
    {
    }

    final class WorkerMessageHandledEvent extends WorkerEvent
    {
    }

    final class WorkerMessageFailedEvent extends WorkerEvent
    {
    }
}

namespace App\Message {
    final class SendInvoice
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

    final class Dispatcher
    {
        /** @var array<string, list<callable>> */
        public array $listeners = [];

        public function addListener(string $name, callable $fn, int $priority = 0): void
        {
            $this->listeners[$name][] = $fn;
        }

        public function dispatch(string $name, object $event): void
        {
            foreach ($this->listeners[$name] ?? [] as $fn) {
                $fn($event);
            }
        }
    }

    final class Container
    {
        public function __construct(public Dispatcher $events, private bool $broken = false)
        {
        }

        public function has(string $id): bool
        {
            return $id === 'event_dispatcher';
        }

        public function get(string $id): object
        {
            if ($this->broken) {
                throw new LogicException('container is broken');
            }
            return $this->events;
        }
    }

    final class Kernel implements Symfony\Component\HttpKernel\KernelInterface
    {
        public function __construct(private string $env, private Container $container, private bool $bootFails = false)
        {
        }

        public function getEnvironment(): string
        {
            return $this->env;
        }

        public function boot(): void
        {
            if ($this->bootFails) {
                throw new RuntimeException('bad config');
            }
        }

        public function getContainer(): Container
        {
            return $this->container;
        }
    }

    final class Envelope
    {
        public function __construct(private object $message)
        {
        }

        public function getMessage(): object
        {
            return $this->message;
        }

        public function last(string $stamp): ?object
        {
            return null;
        }
    }

    final class ConsoleError
    {
        public function __construct(private Throwable $e)
        {
        }

        public function getError(): Throwable
        {
            return $this->e;
        }

        public function getCommand(): ?object
        {
            return null;
        }
    }

    final class Attributes
    {
        public function get(string $k): mixed
        {
            return $k === '_controller' ? 'App\Controller\OrderController::show' : null;
        }
    }

    final class Request
    {
        public Attributes $attributes;

        public function __construct()
        {
            $this->attributes = new Attributes();
        }
    }

    final class KernelEvent
    {
        public function __construct(private bool $main)
        {
        }

        public function isMainRequest(): bool
        {
            return $this->main;
        }

        public function getRequest(): Request
        {
            return new Request();
        }

        public function getArguments(): array
        {
            return [];
        }
    }

    final class KernelException
    {
        public function isMainRequest(): bool
        {
            return true;
        }

        public function __construct(private Throwable $e)
        {
        }

        public function getThrowable(): Throwable
        {
            return $this->e;
        }
    }

    /** @return list<array<string, mixed>> */
    function queued(): array
    {
        $q = new ReflectionProperty(\Glint\Transport::class, 'queue');
        $q->setAccessible(true);
        return $q->getValue();
    }

    $mode = $argv[1] ?? 'dev';
    putenv('GLINT_URL=http://127.0.0.1:9'); // nothing listens; held events are never sent
    putenv('GLINT_ENABLED');
    putenv('APP_ENV');
    \Glint\Transport::hold(); // keep what is queued, so this test can read it
    $problems = [];

    if ($mode === 'preload') {
        $app = sys_get_temp_dir() . '/glint-sf-' . getmypid();
        @mkdir("$app/vendor/symfony/runtime", 0777, true);
        @mkdir("$app/bin");
        touch("$app/bin/console");
        touch("$app/vendor/symfony/runtime/SymfonyRuntime.php");
        $default = "\$runtime = \$_SERVER['APP_RUNTIME'] ?? \$_ENV['APP_RUNTIME'] ?? 'Symfony\\\\Component\\\\Runtime\\\\SymfonyRuntime';\n";
        file_put_contents("$app/vendor/autoload_runtime.php", "<?php\n" . str_replace('SymfonyRuntime', 'SwooleRuntime', $default));
        \Glint\Symfony::preload($app);
        if (isset($_SERVER['APP_RUNTIME'])) {
            $problems[] = 'replaced a runtime the app chose in composer.json';
        }
        file_put_contents("$app/vendor/autoload_runtime.php", "<?php\n" . $default);
        \Glint\Symfony::preload($app);
        if (($_SERVER['APP_RUNTIME'] ?? null) !== 'Glint\SymfonyRuntime') {
            $problems[] = 'the default runtime was not replaced: ' . var_export($_SERVER['APP_RUNTIME'] ?? null, true);
        }
        array_map('unlink', ["$app/bin/console", "$app/vendor/symfony/runtime/SymfonyRuntime.php", "$app/vendor/autoload_runtime.php"]);
        @rmdir("$app/vendor/symfony/runtime");
        @rmdir("$app/vendor/symfony");
        @rmdir("$app/vendor");
        @rmdir("$app/bin");
        @rmdir($app);
    } elseif ($mode === 'dev') {
        $events = new Dispatcher();
        \Glint\Symfony::attach(new Kernel('dev', new Container($events)));
        glint('before the worker');

        $e = new LogicException('stock went negative');
        $events->dispatch('kernel.exception', new KernelException($e));
        $events->dispatch('console.error', new ConsoleError($e)); // the same error: once

        $env = new Envelope(new App\Message\SendInvoice());
        $events->dispatch('Symfony\Component\Messenger\Event\WorkerMessageReceivedEvent', new Symfony\Component\Messenger\Event\WorkerMessageReceivedEvent($env));
        glint('in the handler');
        $events->dispatch('Symfony\Component\Messenger\Event\WorkerMessageHandledEvent', new Symfony\Component\Messenger\Event\WorkerMessageHandledEvent($env));
        $inner = new DomainException('no customer');
        $events->dispatch('Symfony\Component\Messenger\Event\WorkerMessageReceivedEvent', new Symfony\Component\Messenger\Event\WorkerMessageReceivedEvent($env));
        $events->dispatch('Symfony\Component\Messenger\Event\WorkerMessageFailedEvent', new Symfony\Component\Messenger\Event\WorkerMessageFailedEvent($env, new Symfony\Component\Messenger\Exception\HandlerFailedException('Handling failed', 0, $inner)));
        glint('after the worker');

        $q = queued();
        $exceptions = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.exception'));
        $roots = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.measure'));
        $values = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.value'));
        if (count($exceptions) !== 2) {
            $problems[] = 'expected 2 exceptions, got ' . count($exceptions);
        } else {
            if ($exceptions[0]['payload']['message'] !== 'stock went negative' || ($exceptions[0]['meta']['label'] ?? '') !== 'Symfony') {
                $problems[] = 'first exception: ' . json_encode($exceptions[0]['payload']['message']);
            }
            if ($exceptions[1]['payload']['class'] !== 'DomainException') {
                $problems[] = 'the Messenger wrapper was not unwrapped: ' . $exceptions[1]['payload']['class'];
            }
            if (($exceptions[1]['payload']['context']['job'] ?? null) !== 'App\Message\SendInvoice') {
                $problems[] = 'the failed message is not in the context';
            }
        }
        $names = array_map(static fn ($e) => $e['payload']['name'], $roots);
        if ($names !== ['job App\Message\SendInvoice', 'job App\Message\SendInvoice → failed']) {
            $problems[] = 'roots: ' . json_encode($names);
        } else {
            if ($roots[0]['run'] === $roots[1]['run'] || !str_starts_with($roots[0]['run'], 'php-job-')) {
                $problems[] = 'each message must be a run of its own';
            }
            if (($roots[1]['meta']['level'] ?? null) !== 'error' || isset($roots[0]['meta']['level'])) {
                $problems[] = 'only the failed message is an error';
            }
            if ($values[1]['run'] !== $roots[0]['run'] || ($values[1]['parent'] ?? null) !== $roots[0]['id']) {
                $problems[] = 'what a handler sends must belong to its message';
            }
            if ($exceptions !== [] && ($exceptions[1]['run'] ?? null) !== $roots[1]['run']) {
                $problems[] = "the handler's exception must belong to its message";
            }
            if (end($values)['run'] !== $values[0]['run']) {
                $problems[] = 'the worker did not get its own run back';
            }
        }
    } elseif ($mode === 'trace') {
        // A web request: phases from the kernel's events, a component on each query and error.
        $tmp = sys_get_temp_dir() . '/glint-sf-trace-' . getmypid();
        $files = [
            'vendor/doctrine/dbal/src/Conn.php' => "<?php\nfunction dbal_run(string \$sql): void { \\Glint\\Symfony::query(\$sql, [], 'default', 1.0, null, null); }\n",
            'vendor/acme/audit/src/Audit.php' => "<?php\nfunction acme_audit(): void { dbal_run('INSERT INTO audit'); }\n",
            'src/Controller/OrderController.php' => "<?php\nfunction order_show(): \\Throwable { dbal_run('SELECT * FROM orders'); acme_audit(); return new \\LogicException('stock went negative'); }\n",
        ];
        foreach ($files as $path => $code) {
            @mkdir(dirname("$tmp/$path"), 0777, true);
            file_put_contents("$tmp/$path", $code);
            require_once "$tmp/$path";
        }
        $web = new ReflectionProperty(\Glint\Symfony::class, 'web');
        $web->setAccessible(true);
        $web->setValue(null, true);
        $_SERVER['REQUEST_METHOD'] = 'GET';
        $_SERVER['REQUEST_URI'] = '/orders/7';
        $events = new Dispatcher();
        \Glint\Symfony::attach(new Kernel('dev', new Container($events)));
        $main = new KernelEvent(true);
        $events->dispatch('kernel.request', $main);
        dbal_run('SELECT * FROM sessions'); // the framework's own
        $events->dispatch('kernel.controller', $main);
        $events->dispatch('kernel.controller_arguments', $main);
        $err = order_show();
        $events->dispatch('kernel.request', new KernelEvent(false)); // a sub-request: no new phase
        glint('in the controller');
        $events->dispatch('kernel.exception', new KernelException($err));
        $events->dispatch('kernel.response', $main);
        $events->dispatch('kernel.terminate', $main);
        \Glint\Symfony::shutdown();
        foreach (array_reverse(array_keys($files)) as $path) {
            @unlink("$tmp/$path");
            for ($d = dirname("$tmp/$path"); strlen($d) > strlen($tmp); $d = dirname($d)) {
                @rmdir($d);
            }
        }
        @rmdir($tmp);

        $q = queued();
        $byId = array_column($q, null, 'id');
        $parentName = static fn (array $e): ?string => $byId[$e['parent'] ?? '']['payload']['name'] ?? null;
        $measures = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.measure'));
        $root = end($measures);
        $names = array_map(static fn ($e) => $e['payload']['name'], array_filter($measures, static fn ($e) => ($e['parent'] ?? null) === $root['id']));
        if (array_values($names) !== ['boot', 'kernel.request', 'controller OrderController::show', 'kernel.exception', 'kernel.response', 'kernel.terminate']) {
            $problems[] = 'phases: ' . json_encode(array_values($names));
        }
        $sql = array_map(static fn ($e) => [$e['payload']['sql'], $e['payload']['component'] ?? null, $parentName($e)], array_values(array_filter($q, static fn ($e) => $e['kind'] === 'sql.query')));
        if ($sql !== [['SELECT * FROM sessions', null, 'kernel.request'], ['SELECT * FROM orders', 'app', 'controller OrderController::show'], ['INSERT INTO audit', 'package acme/audit', 'controller OrderController::show']]) {
            $problems[] = 'queries: ' . json_encode($sql);
        }
        $ex = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.exception'))[0] ?? [];
        if (($ex['payload']['context']['component'] ?? null) !== 'app' || $parentName($ex) !== 'kernel.exception') {
            $problems[] = 'exception: ' . json_encode([$ex['payload']['context'] ?? null, $parentName($ex)]);
        }
        $value = array_values(array_filter($q, static fn ($e) => $e['kind'] === 'core.value'))[0] ?? [];
        if ($parentName($value) !== 'controller OrderController::show') {
            $problems[] = 'glint() went to ' . json_encode($parentName($value));
        }
        $want = [['name' => 'app', 'queries' => 1, 'query_ms' => 1.0, 'problems' => 1], ['name' => 'Symfony', 'queries' => 1, 'query_ms' => 1.0], ['name' => 'package acme/audit', 'queries' => 1, 'query_ms' => 1.0]];
        if (($root['payload']['components'] ?? null) !== $want) {
            $problems[] = 'components: ' . json_encode($root['payload']['components'] ?? null);
        }
        if (($root['payload']['name'] ?? '') !== 'GET /orders/7 · OrderController::show') {
            $problems[] = 'root: ' . json_encode($root['payload']['name'] ?? null);
        }
    } elseif ($mode === 'prod') {
        $events = new Dispatcher();
        \Glint\Symfony::attach(new Kernel('prod', new Container($events)));
        glint('from a production app');
        if ($events->listeners !== []) {
            $problems[] = 'listeners added in production';
        }
        if (queued() !== []) {
            $problems[] = 'events queued in production';
        }
    } elseif ($mode === 'broken') {
        // A kernel that does not boot and a container that throws change nothing.
        \Glint\Symfony::attach(new Kernel('dev', new Container(new Dispatcher()), true));
        $r = new ReflectionProperty(\Glint\Symfony::class, 'attached');
        $r->setAccessible(true);
        $r->setValue(null, false);
        \Glint\Symfony::attach(new Kernel('dev', new Container(new Dispatcher(), true)));
        $r->setValue(null, false);
        \Glint\Symfony::attach('not a kernel');
        $r->setValue(null, false);
        \Glint\Symfony::attach(null);
        \Glint\Symfony::onMessageDone(new stdClass());
        \Glint\Symfony::query('SELECT 1', [], 'default', 1.0, null, null);
    }

    \Glint\Transport::release(false);
    echo $problems === [] ? "ok\n" : implode('; ', $problems) . "\n";
}
