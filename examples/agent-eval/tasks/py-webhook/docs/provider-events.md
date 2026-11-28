# Provider reference: the payment object (excerpt)

Copied from the provider's API reference, version 2026-09.

| Field | Type | Notes |
|---|---|---|
| `id` | string | `pay_...` |
| `amount` | integer | in the currency's minor unit (cents); zero-decimal currencies as is |
| `currency` | string | lowercase ISO 4217 |
| `metadata` | object | your key-value pairs, set when you create the payment through the API |
| `payment_link` | string or null | the payment link that created this payment, if any |
| `client_reference_id` | string or null | your reference, as passed to a payment link or hosted checkout page |
| `customer` | string or null | `cus_...` |

Payments created by a payment link or a hosted checkout page have empty `metadata` unless the link
itself defines some; the reference you passed to the link is in `client_reference_id`.
