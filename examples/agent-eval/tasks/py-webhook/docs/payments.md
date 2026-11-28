# Payments

We take payments through the provider's API and hear about them through webhooks
(`POST /webhooks/payments`, `app.py`). Each delivery is an event:

```json
{"id": "evt_...", "type": "payment.succeeded", "data": {"object": { ...the payment... }}}
```

A payment carries `id`, `amount` (integer, minor units), `currency` and `metadata`. When the
checkout creates a payment it puts our order id into `metadata.order_id`.

Events we act on: `payment.succeeded` (the order is paid), `refund.created` (refunded).
