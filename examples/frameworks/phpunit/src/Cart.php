<?php

declare(strict_types=1);

namespace Shop;

use Monolog\Handler\StreamHandler;
use Monolog\Logger;

final class Cart
{
    private const PRICES = ['apple' => 20, 'pear' => 21];

    /** @param list<string> $items */
    public static function total(array $items): int
    {
        return array_sum(array_map([self::class, 'price'], $items)) - 1; // bug: an old discount left in
    }

    public static function price(string $item): int
    {
        if (!isset(self::PRICES[$item])) {
            throw new \InvalidArgumentException("no price for $item");
        }
        return self::PRICES[$item];
    }

    /** Catches its failure and logs it, as many jobs do: nothing crashes. */
    public static function nightlyJob(): string
    {
        $log = new Logger('shop');
        $log->pushHandler(new StreamHandler('php://stderr'));
        if (class_exists(\Glint\MonologHandler::class)) {
            $log->pushHandler(new \Glint\MonologHandler()); // the one line Monolog needs outside Laravel
        }
        try {
            self::price('plum');
        } catch (\Throwable $e) {
            $log->error('nightly job: price lookup failed', ['exception' => $e]);
        }
        return 'done';
    }
}
