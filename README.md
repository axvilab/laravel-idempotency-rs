<p align="center">
  <img src="https://raw.githubusercontent.com/axvilab/laravel-idempotency-rs/main/assets/logo.png" alt="laravel-idempotency" width="128">
</p>

# laravel-idempotency

<p>
  <a href="https://crates.io/crates/laravel-idempotency"><img src="https://img.shields.io/crates/v/laravel-idempotency.svg" alt="crates.io"></a>
  <a href="https://docs.rs/laravel-idempotency"><img src="https://img.shields.io/docsrs/laravel-idempotency" alt="docs.rs"></a>
  <a href="https://github.com/axvilab/laravel-idempotency-rs/actions/workflows/ci.yml"><img src="https://github.com/axvilab/laravel-idempotency-rs/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="#license"><img src="https://img.shields.io/crates/l/laravel-idempotency.svg" alt="MIT or Apache-2.0"></a>
</p>

Idempotency keys for [Laravel Rust](https://github.com/laravel/rust-framework). A client that sends
a `POST` with an `Idempotency-Key` header and sends it again, because the connection dropped before
the answer came, gets the first answer back: the handler runs once, and a payment isn't taken twice.

```rust
use laravel_idempotency::Idempotent;

route.post("/payments", pay).middleware(Idempotent::new().required());
```

```http
POST /payments
Idempotency-Key: "8e03978e-40d5-43e8-bc93-6894a57f9324"
```

The answers follow the IETF draft
[The Idempotency-Key HTTP Header Field](https://datatracker.ietf.org/doc/draft-ietf-httpapi-idempotency-key-header/):

| The request | The answer |
|---|---|
| a key seen before, with the same body | the first answer again, with `Idempotent-Replayed: true` |
| a key seen before, with another body | `422`, as `application/problem+json` |
| a key whose first request is still running | `409` |
| no key where `.required()` | `400` |

A JSON body is compared by its values, so the order of its keys and its spacing don't matter. Server
errors (5xx) aren't kept, so the client may try again. `Set-Cookie` is never replayed.

## Settings

```rust
use std::time::Duration;
use laravel_idempotency::{Fingerprint, Idempotent, Scope};

Idempotent::new()
    .required()                          // a request without a key is a 400
    .expires(Duration::from_hours(24))   // how long an answer is kept (a day by default)
    .running(Duration::from_secs(60))    // how long a first request may run before another may
    .store("redis")                      // the cache store; the default store otherwise
    .scope(Scope::Caller)                // keys apart per Authorization header or session (default),
                                         // or Scope::Global
    .fingerprint(Fingerprint::Body)      // compare bodies (default), or Fingerprint::None
    .body_limit(1024 * 1024);            // the largest body kept, in bytes
```

The middleware works on `POST` and `PATCH` requests; others pass through. Keys and answers live in
the application's cache, and a key's first request holds a cache lock, so the store must support
locks. It is tested on the memory and Redis stores and on the database store with SQLite,
PostgreSQL and MySQL.

## Testing

```sh
cargo test
# the other stores, against disposable servers
IDEMPOTENCY_TEST_REDIS_URL=redis://127.0.0.1:6379 \
IDEMPOTENCY_TEST_POSTGRES_URL=postgres://postgres:secret@127.0.0.1:5432/postgres \
IDEMPOTENCY_TEST_MYSQL_URL=mysql://root:secret@127.0.0.1:3306/idempotency \
  cargo test --features redis,postgres,mysql
```

## License

MIT or Apache-2.0, at your option.
