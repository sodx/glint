<?php

declare(strict_types=1);

namespace Glint;

use Throwable;

/**
 * Symfony, with no bundle and no code: `glint install` prepends Glint to every PHP process, and
 * when it runs inside a Symfony app (public/index.php, bin/console, messenger:consume) this class
 * hooks into the kernel once it boots.
 *
 * How it gets in: public/index.php and bin/console start through Symfony Runtime
 * (vendor/autoload_runtime.php), which creates the runtime class named by APP_RUNTIME. When the
 * app uses the default SymfonyRuntime and APP_RUNTIME is not set, preload() names
 * SymfonyRuntime.php in this folder instead: the same class with one change, it hands the kernel
 * to attach() before running it. An app with its own runtime (FrankenPHP worker mode, Swoole,
 * RoadRunner, Bref) or without Symfony Runtime (Symfony before 5.3) is left alone.
 *
 * What it reports:
 * - each HTTP request as one run with one root event (a core.measure): method, route pattern,
 *   controller, status, time, memory, number of queries; everything else nests under it;
 * - every Doctrine DBAL query (sql.query) with its bindings, time and the app line that ran it;
 * - exceptions the kernel catches (kernel.exception, 4xx HTTP exceptions left out) and the
 *   errors of console commands (console.error), once each;
 * - Messenger: in a worker (messenger:consume) each message is a run of its own, with the message
 *   as root ("job App\Message\SendMail → failed").
 *
 * GLINT_SYMFONY=off (environment) turns it off. APP_ENV=prod or production is left alone.
 */
final class Symfony
{
    private static bool $preloaded = false;
    private static bool $attached = false;
    private static bool $off = true;
    private static float $t0 = 0.0;
    private static ?string $root = null;
    private static ?object $container = null;
    private static int $queries = 0;
    private static float $sqlMs = 0.0;
    private static ?object $request = null;
    private static ?int $status = null;
    private static bool $consuming = false;
    /** @var array<int, true> spl_object_id of exceptions already sent */
    private static array $reported = [];
    /** @var list<array{root: string, run: ?string, t0: float, queries: int, sql_ms: float, name: string, transport: ?string, cli: bool}> */
    private static array $jobs = [];

    /**
     * Called by the prepend file when the script belongs to a Symfony app at $base: names Glint's
     * runtime class, so the kernel is handed over before it runs. Nothing else happens here.
     */
    public static function preload(string $base): void
    {
        try {
            if (self::$preloaded || self::disabledByEnv()) {
                return;
            }
            $path = (string) parse_url((string) ($_SERVER['REQUEST_URI'] ?? '/'), PHP_URL_PATH);
            if (PHP_SAPI !== 'cli' && preg_match('#^/(_wdt|_profiler)(/|$)#', $path)) {
                return; // the web debug toolbar's own requests
            }
            if (($_SERVER['APP_RUNTIME'] ?? $_ENV['APP_RUNTIME'] ?? getenv('APP_RUNTIME')) || !is_file(__DIR__ . '/SymfonyRuntime.php')) {
                return; // the app chose a runtime
            }
            // Only where the app runs on the default SymfonyRuntime: a runtime set in
            // composer.json (extra.runtime.class) is written into this file instead.
            $boot = @file_get_contents($base . '/vendor/autoload_runtime.php', false, null, 0, 8192);
            if (!is_string($boot) || !str_contains($boot, "?? 'Symfony\\\\Component\\\\Runtime\\\\SymfonyRuntime'")) {
                return;
            }
            if (!is_file($base . '/vendor/symfony/runtime/SymfonyRuntime.php')) {
                return;
            }
            self::$preloaded = true;
            self::$t0 = (float) ($_SERVER['REQUEST_TIME_FLOAT'] ?? microtime(true));
            $_SERVER['APP_RUNTIME'] = SymfonyRuntime::class;
        } catch (Throwable) {
            // never break the app
        }
    }

    /**
     * Hooks into the kernel of $app: a Symfony\Component\HttpKernel\KernelInterface, or a console
     * Application that has one. Called by SymfonyRuntime::getRunner(); safe to call more than once.
     */
    public static function attach(mixed $app): void
    {
        if (self::$attached) {
            return;
        }
        self::$attached = true;
        try {
            $kernel = null;
            if (is_object($app) && is_a($app, 'Symfony\Component\HttpKernel\KernelInterface')) {
                $kernel = $app;
            } elseif (is_object($app) && method_exists($app, 'getKernel')) {
                $kernel = $app->getKernel();
            }
            if (!is_object($kernel) || !method_exists($kernel, 'getEnvironment') || self::disabledByEnv()) {
                return;
            }
            $env = strtolower((string) $kernel->getEnvironment());
            $forced = in_array(strtolower(trim((string) Transport::env('GLINT_ENABLED'))), ['1', 'true', 'on'], true);
            if (in_array($env, ['prod', 'production'], true) && !$forced) {
                Transport::configure(null, false, null); // nothing leaves a production app
                return;
            }
            if (!Transport::newId()) {
                return; // sending is off
            }
            try {
                // Booting now (handle() and the console would a moment later) gives the
                // container. When booting fails, the app fails the same way when it boots.
                $kernel->boot();
            } catch (Throwable) {
                return;
            }
            $container = $kernel->getContainer();
            if (!is_object($container) || !$container->has('event_dispatcher')) {
                return;
            }
            self::$container = $container;
            $events = $container->get('event_dispatcher');
            self::$off = false;

            if (PHP_SAPI !== 'cli') {
                if (self::$t0 === 0.0) {
                    self::$t0 = (float) ($_SERVER['REQUEST_TIME_FLOAT'] ?? microtime(true));
                }
                self::$root = Transport::newId();
                if (self::$root !== null) {
                    Transport::pushScope(self::$root);
                }
                register_shutdown_function([self::class, 'shutdown']);
                $events->addListener('kernel.response', [self::class, 'onResponse'], -4096);
            }
            $events->addListener('kernel.exception', [self::class, 'onException'], 4096);
            $events->addListener('console.error', [self::class, 'onConsoleError'], 4096);
            $m = 'Symfony\Component\Messenger\Event\\';
            $events->addListener($m . 'WorkerStartedEvent', [self::class, 'onWorkerStarted']);
            $events->addListener($m . 'WorkerStoppedEvent', [self::class, 'onWorkerStopped']);
            $events->addListener($m . 'WorkerMessageReceivedEvent', [self::class, 'onMessageReceived'], 4096);
            $events->addListener($m . 'WorkerMessageHandledEvent', [self::class, 'onMessageDone'], -4096);
            $events->addListener($m . 'WorkerMessageFailedEvent', [self::class, 'onMessageDone'], 4096);

            self::doctrine($container);
        } catch (Throwable) {
            self::$off = true;
        }
    }

    private static function disabledByEnv(): bool
    {
        $v = getenv('GLINT_SYMFONY');
        return $v !== false && in_array(strtolower($v), ['0', 'off', 'false', 'no'], true);
    }

    // ------------------------------------------------------------------ Doctrine DBAL

    /** Wraps the driver of every DBAL connection not connected yet (DBAL 3.2 and later). */
    private static function doctrine(object $container): void
    {
        try {
            if (!$container->has('doctrine') || !interface_exists('Doctrine\DBAL\Driver\Middleware')
                || !class_exists('Doctrine\DBAL\Driver\Middleware\AbstractConnectionMiddleware')) {
                return;
            }
            require_once __DIR__ . '/SymfonyDoctrine.php';
            $registry = $container->get('doctrine');
            foreach ((array) $registry->getConnectionNames() as $name => $id) {
                $conn = $container->get((string) $id);
                if (!is_object($conn) || !is_a($conn, 'Doctrine\DBAL\Connection') || $conn->isConnected()) {
                    continue;
                }
                for ($class = new \ReflectionClass($conn); $class !== false; $class = $class->getParentClass()) {
                    $prop = $class->hasProperty('_driver') ? $class->getProperty('_driver') : ($class->hasProperty('driver') ? $class->getProperty('driver') : null);
                    if ($prop === null || $prop->isStatic() || (method_exists($prop, 'isReadOnly') && $prop->isReadOnly())) {
                        continue;
                    }
                    $prop->setAccessible(true);
                    $driver = $prop->getValue($conn);
                    if (is_object($driver) && !$driver instanceof DoctrineDriver) {
                        $prop->setValue($conn, new DoctrineDriver($driver, (string) $name));
                    }
                    break;
                }
            }
        } catch (Throwable) {
        }
    }

    /**
     * One statement run through DBAL (SymfonyDoctrine.php).
     *
     * @param array<int|string, mixed> $bindings
     */
    public static function query(string $sql, array $bindings, string $conn, float $ms, ?int $rows, ?Throwable $error): void
    {
        if (self::$off) {
            return;
        }
        try {
            if (self::$consuming && self::$jobs === []) {
                return; // a Messenger worker polling its transport between messages
            }
            self::$queries++;
            self::$sqlMs += $ms;
            if (self::$jobs !== []) {
                $j = count(self::$jobs) - 1;
                self::$jobs[$j]['queries']++;
                self::$jobs[$j]['sql_ms'] += $ms;
            }
            $payload = ['sql' => $sql, 'duration_ms' => round($ms, 3), 'conn' => $conn];
            if ($bindings !== []) {
                ksort($bindings);
                $payload['bindings'] = array_map(static fn ($b) => $b instanceof \DateTimeInterface ? $b->format('Y-m-d H:i:s') : Encoder::encode($b), array_values($bindings));
            }
            if ($rows !== null) {
                $payload['rows'] = $rows;
            }
            $meta = [];
            if ($error !== null) {
                $payload['error'] = get_class($error) . ': ' . $error->getMessage();
                $meta['level'] = 'error';
            }
            Transport::emitAt('sql.query', $payload, $meta, self::appSite());
        } catch (Throwable) {
        }
    }

    /** @return array<string, mixed> the first frame of the app's own code */
    private static function appSite(): array
    {
        $bt = debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS, 60);
        foreach ($bt as $i => $frame) {
            $file = $frame['file'] ?? '';
            if ($file === '' || str_contains($file, '/vendor/') || str_contains($file, '/var/cache/') || str_starts_with($file, __DIR__ . '/')) {
                continue;
            }
            $caller = $bt[$i + 1] ?? [];
            $fn = isset($caller['function']) ? (($caller['class'] ?? '') . ($caller['type'] ?? '') . $caller['function']) : null;
            return ['file' => $file, 'line' => (int) ($frame['line'] ?? 0), 'fn' => $fn];
        }
        return [];
    }

    // ------------------------------------------------------------------ exceptions

    public static function onException(object $e): void
    {
        if (self::$off) {
            return;
        }
        try {
            $ex = method_exists($e, 'getThrowable') ? $e->getThrowable() : null;
            if (!$ex instanceof Throwable) {
                return;
            }
            // 404, 403 and friends are answers, not failures (Laravel does not report them either)
            if (is_a($ex, 'Symfony\Component\HttpKernel\Exception\HttpExceptionInterface') && method_exists($ex, 'getStatusCode') && $ex->getStatusCode() < 500) {
                return;
            }
            self::report($ex);
        } catch (Throwable) {
        }
    }

    public static function onConsoleError(object $e): void
    {
        if (self::$off) {
            return;
        }
        try {
            $ex = method_exists($e, 'getError') ? $e->getError() : null;
            $command = method_exists($e, 'getCommand') ? $e->getCommand() : null;
            if ($ex instanceof Throwable) {
                self::report($ex, ['command' => is_object($command) && method_exists($command, 'getName') ? $command->getName() : null]);
            }
        } catch (Throwable) {
        }
    }

    /**
     * Sends $e once, with the request or message it happened in. A Messenger
     * HandlerFailedException is unwrapped: the handler's own exception has the app's frames.
     *
     * @param array<string, mixed> $extra
     */
    public static function report(Throwable $e, array $extra = []): void
    {
        if (self::$off) {
            return;
        }
        try {
            if (is_a($e, 'Symfony\Component\Messenger\Exception\HandlerFailedException') && $e->getPrevious() !== null) {
                $e = $e->getPrevious();
            }
            if (isset(self::$reported[spl_object_id($e)])) {
                return;
            }
            self::$reported[spl_object_id($e)] = $e; // kept alive, so the id is not reused
            $payload = Glint::exceptionData($e);
            $context = self::requestContext() + $extra;
            if (self::$jobs !== []) {
                $context['job'] = self::$jobs[count(self::$jobs) - 1]['name'];
            }
            $context = array_filter($context, static fn ($v) => $v !== null);
            if ($context !== []) {
                $payload['context'] = $context;
            }
            $site = [];
            foreach ($payload['frames'] ?? [] as $f) {
                if (!($f['vendor'] ?? false) && isset($f['file']) && !str_starts_with((string) $f['file'], __DIR__ . '/')) {
                    $site = ['file' => $f['file'], 'line' => $f['line'] ?? 0, 'fn' => $f['fn'] ?? null];
                    break;
                }
            }
            Transport::emitAt('core.exception', $payload, ['level' => 'error', 'label' => 'Symfony'], $site);
        } catch (Throwable) {
        }
    }

    /** @return array<string, mixed> */
    private static function requestContext(): array
    {
        if (PHP_SAPI === 'cli') {
            return [];
        }
        [$route, $controller] = self::route();
        return array_filter([
            'method' => $_SERVER['REQUEST_METHOD'] ?? null,
            'url' => self::url(),
            'route' => $route,
            'controller' => $controller,
        ], static fn ($v) => $v !== null);
    }

    private static function url(): string
    {
        return ((($_SERVER['HTTPS'] ?? '') === 'on') ? 'https' : 'http') . '://' . ($_SERVER['HTTP_HOST'] ?? 'localhost') . ($_SERVER['REQUEST_URI'] ?? '/');
    }

    // ------------------------------------------------------------------ the request

    public static function onResponse(object $e): void
    {
        try {
            $main = method_exists($e, 'isMainRequest') ? $e->isMainRequest() : (method_exists($e, 'isMasterRequest') ? $e->isMasterRequest() : true);
            if (!$main) {
                return;
            }
            self::$request = method_exists($e, 'getRequest') ? $e->getRequest() : null;
            $res = method_exists($e, 'getResponse') ? $e->getResponse() : null;
            if (is_object($res) && method_exists($res, 'getStatusCode')) {
                self::$status = (int) $res->getStatusCode();
            }
        } catch (Throwable) {
        }
    }

    /**
     * The route pattern ("/orders/{id}") and controller ("App\Controller\OrderController::show")
     * of the main request, when routing found them.
     *
     * @return array{0: ?string, 1: ?string}
     */
    private static function route(): array
    {
        try {
            $req = self::$request;
            if ($req === null && self::$container !== null && self::$container->has('request_stack')) {
                $stack = self::$container->get('request_stack');
                $req = method_exists($stack, 'getMainRequest') ? $stack->getMainRequest() : $stack->getMasterRequest();
            }
            if (!is_object($req) || !isset($req->attributes)) {
                return [null, null];
            }
            $controller = $req->attributes->get('_controller');
            $controller = is_string($controller) ? $controller : null;
            $name = $req->attributes->get('_route');
            $route = null;
            if (is_string($name) && self::$container !== null && self::$container->has('router')) {
                $r = self::$container->get('router')->getRouteCollection()->get($name);
                $route = is_object($r) ? (string) $r->getPath() : null;
            }
            return [$route, $controller];
        } catch (Throwable) {
            return [null, null];
        }
    }

    public static function shutdown(): void
    {
        if (self::$off || self::$root === null) {
            return;
        }
        try {
            Transport::popScope();
            $status = self::$status ?? (http_response_code() ?: null);
            $method = (string) ($_SERVER['REQUEST_METHOD'] ?? 'GET');
            $path = (string) parse_url((string) ($_SERVER['REQUEST_URI'] ?? '/'), PHP_URL_PATH);
            [$route, $controller] = self::route();
            $short = is_string($controller) ? preg_replace('#^App\\\\Controller\\\\#', '', $controller) : null;
            $name = trim("{$method} " . ($route ?? $path) . ($status ? " → {$status}" : '') . ($short ? " · {$short}" : ''));
            $payload = array_filter([
                'name' => $name,
                'duration_ms' => round((microtime(true) - self::$t0) * 1000, 1),
                'memory_bytes' => memory_get_peak_usage(true),
                'method' => $method,
                'url' => self::url(),
                'route' => $route,
                'action' => $controller,
                'status' => $status,
                'queries' => self::$queries,
                'sql_ms' => round(self::$sqlMs, 2),
                'request' => Transport::request(),
                'replay_of' => Transport::replayOf(),
            ], static fn ($v) => $v !== null);
            $meta = ['label' => 'Symfony'];
            if ($status !== null && $status >= 500) {
                $meta['level'] = 'error';
            }
            Transport::emitAt('core.measure', $payload, $meta, self::methodSite($controller) ?? [], self::$root);
        } catch (Throwable) {
        }
    }

    /** @return array{file: string, line: int, fn: string}|null "Class::method" or an invokable class */
    private static function methodSite(?string $callable): ?array
    {
        if ($callable === null || $callable === '') {
            return null;
        }
        try {
            [$class, $method] = str_contains($callable, '::') ? explode('::', $callable, 2) : [$callable, '__invoke'];
            if (!class_exists($class) || !method_exists($class, $method)) {
                return null;
            }
            $r = new \ReflectionMethod($class, $method);
            $file = $r->getFileName();
            return $file ? ['file' => $file, 'line' => (int) $r->getStartLine(), 'fn' => $class . '::' . $method] : null;
        } catch (Throwable) {
            return null;
        }
    }

    // ------------------------------------------------------------------ Messenger

    public static function onWorkerStarted(object $e): void
    {
        self::$consuming = true;
    }

    public static function onWorkerStopped(object $e): void
    {
        self::$consuming = false;
    }

    public static function onMessageReceived(object $e): void
    {
        if (self::$off) {
            return;
        }
        try {
            while (self::$jobs !== []) {
                self::closeJob(array_pop(self::$jobs)); // one that never finished (not handled)
            }
            $envelope = method_exists($e, 'getEnvelope') ? $e->getEnvelope() : null;
            $message = is_object($envelope) && method_exists($envelope, 'getMessage') ? $envelope->getMessage() : null;
            $root = Transport::newId();
            if ($root === null) {
                return;
            }
            // A worker handles many messages: each is a run of its own.
            $cli = PHP_SAPI === 'cli';
            $run = $cli ? Transport::setRun('php-job-' . $root) : null;
            Transport::pushScope($root);
            self::$jobs[] = [
                'root' => $root, 'run' => $run, 't0' => microtime(true), 'queries' => 0, 'sql_ms' => 0.0,
                'name' => is_object($message) ? get_class($message) : 'message',
                'transport' => method_exists($e, 'getReceiverName') ? (string) $e->getReceiverName() : null,
                'cli' => $cli,
            ];
        } catch (Throwable) {
        }
    }

    public static function onMessageDone(object $e): void
    {
        if (self::$off || self::$jobs === []) {
            return;
        }
        try {
            $failed = str_ends_with(get_class($e), 'WorkerMessageFailedEvent');
            $ex = $failed && method_exists($e, 'getThrowable') ? $e->getThrowable() : null;
            if ($ex instanceof Throwable) {
                self::report($ex); // inside the message's run
            }
            $j = array_pop(self::$jobs);
            $envelope = method_exists($e, 'getEnvelope') ? $e->getEnvelope() : null;
            $handler = null;
            if (is_object($envelope) && method_exists($envelope, 'last')) {
                $stamp = $envelope->last('Symfony\Component\Messenger\Stamp\HandledStamp');
                $handler = is_object($stamp) && method_exists($stamp, 'getHandlerName') ? (string) $stamp->getHandlerName() : null;
            }
            $retry = $failed && method_exists($e, 'willRetry') ? (bool) $e->willRetry() : null;
            self::closeJob($j, $failed, $handler, $retry);
        } catch (Throwable) {
        }
    }

    /** @param array{root: string, run: ?string, t0: float, queries: int, sql_ms: float, name: string, transport: ?string, cli: bool} $j */
    private static function closeJob(array $j, bool $failed = false, ?string $handler = null, ?bool $retry = null): void
    {
        try {
            Transport::popScope();
            $payload = array_filter([
                'name' => 'job ' . $j['name'] . ($failed ? ' → failed' : ''),
                'duration_ms' => round((microtime(true) - $j['t0']) * 1000, 1),
                'memory_bytes' => memory_get_peak_usage(true),
                'job' => $j['name'],
                'transport' => $j['transport'],
                'handler' => $handler,
                'will_retry' => $retry,
                'queries' => $j['queries'],
                'sql_ms' => round($j['sql_ms'], 2),
                'status' => $failed ? 'failed' : 'done',
            ], static fn ($v) => $v !== null);
            $meta = ['label' => 'Symfony job'];
            if ($failed) {
                $meta['level'] = 'error';
            }
            $site = self::methodSite($handler) ?? self::classSite($j['name']);
            Transport::emitAt('core.measure', $payload, $meta, $site, $j['root']);
        } catch (Throwable) {
        }
        if ($j['cli']) {
            Transport::flush(1.0);
            Transport::setRun($j['run']);
        }
    }

    /** @return array<string, mixed> where a message class is declared */
    private static function classSite(string $class): array
    {
        try {
            if (class_exists($class)) {
                $r = new \ReflectionClass($class);
                $file = $r->getFileName();
                return $file ? ['file' => $file, 'line' => (int) $r->getStartLine(), 'fn' => $class] : [];
            }
        } catch (Throwable) {
        }
        return [];
    }
}
