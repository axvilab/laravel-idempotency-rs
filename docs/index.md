---
title: Laravel Idempotency
summary: Run a repeated request once in Laravel Rust, so a payment sent twice is taken once.
order: 1
---

# Laravel Idempotency

A phone sends a payment and loses its connection before the answer comes. It sends the payment again. With this
middleware the second request gets the first answer, and the money is taken once.

```rust
route.post("/payments", pay).middleware(Idempotent::new().required());
```

The client names each action with a key of its own:

```http
POST /payments
Idempotency-Key: "8e03978e-40d5-43e8-bc93-6894a57f9324"
```

Your handler doesn't change. It runs for the first request with a key, and the answer is kept for the others.

## What it does

- Gives the first answer again, status and headers included.
- Refuses a key that comes back [with another body](answers.md).
- Holds back a second request while the first is still running, so two at once can't both pay.
- Keeps the keys of different users apart.
- Keeps answers in your application's cache: memory, Redis or a database.

The answers follow the IETF draft
[The Idempotency-Key HTTP Header Field](https://datatracker.ietf.org/doc/draft-ietf-httpapi-idempotency-key-header/).

Next: [install it](installation.md).
