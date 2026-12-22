---
title: Installation
summary: Add idempotency keys to the routes of a Laravel Rust application.
order: 2
---

# Installation

You need Laravel Rust 0.5.

```toml
[dependencies]
laravel-idempotency = "0.3"
```

There is no provider to register and no table to create. Put the middleware on the routes that must not run twice:

```rust
route.post("/payments", pay).middleware(Idempotent::new().required());
```

Without `.required()` a request that has no key runs as usual.

It looks at `POST` and `PATCH` only. The other methods pass through, as repeating them does no harm.

## The cache

Keys and answers live in the application's cache. The store must be one that all your servers share, so use Redis or the
database when there is more than one server. A `memory` store is fine on one, and forgets everything when the application
restarts.

To keep them apart from the rest of your cache, [name a store](settings.md).

## Try it

```shell
curl -i -X POST localhost:8000/payments -H 'Idempotency-Key: test-1' -d 'amount=10'
curl -i -X POST localhost:8000/payments -H 'Idempotency-Key: test-1' -d 'amount=10'
```

The second answer is the same and has `idempotent-replayed: true`.
