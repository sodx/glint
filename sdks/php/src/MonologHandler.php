<?php

declare(strict_types=1);

namespace Glint;

use Monolog\Handler\HandlerInterface;
use Throwable;

/**
 * Errors an app catches and logs through Monolog (ERROR and up), sent to Glint marked `handled`.
 * Laravel needs nothing (Glint hooks into its log); elsewhere it is one line where the logger is
 * built:
 *
 *     $logger->pushHandler(new \Glint\MonologHandler());
 *
 * Works with Monolog 2 and 3 (records as arrays or LogRecord objects), passes every record on to
 * the next handler, and never throws.
 */
final class MonologHandler implements HandlerInterface
{
    public function __construct(private int $level = 400)
    {
    }

    public function isHandling(mixed $record): bool
    {
        return self::levelOf($record) >= $this->level;
    }

    public function handle(mixed $record): bool
    {
        try {
            if (self::levelOf($record) >= $this->level) {
                self::send($record);
            }
        } catch (Throwable) {
        }
        return false; // the next handler still gets it
    }

    public function handleBatch(array $records): void
    {
        foreach ($records as $r) {
            $this->handle($r);
        }
    }

    public function close(): void
    {
    }

    private static function levelOf(mixed $record): int
    {
        if (is_array($record)) {
            return (int) ($record['level'] ?? 0);
        }
        $level = $record->level ?? null;
        return is_object($level) ? (int) $level->value : (int) $level;
    }

    private static function send(mixed $record): void
    {
        $message = (string) (is_array($record) ? ($record['message'] ?? '') : $record->message);
        $context = (array) (is_array($record) ? ($record['context'] ?? []) : $record->context);
        $channel = (string) (is_array($record) ? ($record['channel'] ?? 'app') : $record->channel);
        $level = self::levelOf($record) >= 500 ? 'fatal' : 'error';
        $e = $context['exception'] ?? null;
        $meta = ['level' => $level, 'label' => $channel, 'handled' => true];
        if ($e instanceof Throwable) {
            $payload = Glint::exceptionData($e);
            $payload['context'] = ['log' => $message];
            $site = null;
            foreach ($payload['frames'] ?? [] as $f) {
                if (empty($f['vendor']) && isset($f['file'])) {
                    $site = ['file' => $f['file'], 'line' => $f['line'] ?? null];
                    break;
                }
            }
            Transport::emitAt('core.exception', $payload, $meta, $site);
            return;
        }
        unset($context['exception']);
        Transport::emit('core.log', ['message' => $message] + ($context === [] ? [] : ['fields' => Encoder::encode($context)]), $meta);
    }
}
