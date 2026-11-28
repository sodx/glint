<?php
namespace App\Http;

use App\Models\Order;

class OrderController {
    public function store($r) { return Order::create($r); }
}
