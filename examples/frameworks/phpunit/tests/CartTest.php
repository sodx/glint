<?php

declare(strict_types=1);

use PHPUnit\Framework\TestCase;
use Shop\Cart;

final class CartTest extends TestCase
{
    public function testTotal(): void
    {
        $this->assertSame(42, Cart::total(['apple', 'pear']));
    }

    public function testUnknownItem(): void
    {
        $this->assertSame(0, Cart::price('plum'));
    }

    public function testKnownItem(): void
    {
        $this->assertSame(20, Cart::price('apple'));
    }

    public function testLater(): void
    {
        $this->markTestSkipped('later');
    }

    public function testJobLogsAndGoesOn(): void
    {
        $this->assertSame('done', Cart::nightlyJob());
    }
}
