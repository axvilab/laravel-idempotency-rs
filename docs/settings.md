---
title: Settings
summary: How long answers are kept, where, whose keys are whose and how bodies are compared.
order: 4
---

# Settings

They are methods of the middleware, so each route can have its own:

```rust
Idempotent::new()
    .required()
    .expires(Duration::from_hours(24))
    .running(Duration::from_secs(60))
    .store("redis")
    .scope(Scope::Caller)
    .fingerprint(Fingerprint::Body)
    .body_limit(1024 * 1024)
```

| Method | What it sets | Without it |
|---|---|---|
| `.required()` | a request without a key is refused with `400` | it runs as usual |
| `.expires(..)` | how long an answer is kept | 24 hours |
| `.running(..)` | how long the first request may take before another may run in its place | 60 seconds |
| `.store("redis")` | the cache store | the application's default |
| `.scope(..)` | whose keys are told apart | `Scope::Caller` |
| `.fingerprint(..)` | how a repeated body is compared | `Fingerprint::Body` |
| `.body_limit(..)` | the largest body kept, in bytes | 1 MiB |

## Whose key it is

With `Scope::Caller` a key belongs to the caller, known by the `Authorization` header or, without one, by the cookies. Two users
may then use the same key and never see each other's answers. A caller whose token or cookies changed in between counts as a
new one.

`Scope::Global` shares a key between all callers of the route. Use it when the caller isn't a person, such as a webhook
whose sender makes unique keys.

## How long a request may run

If the server dies in the middle of a request, its key stays taken until `.running(..)` is over. Set it longer than your
slowest handler: after that time a second request with the key may run beside the first.

## Large bodies

A request larger than `.body_limit(..)` that has a key is refused with `413`. A larger answer is given once and not
kept, so a repeated request runs again.
