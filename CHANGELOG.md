# Changelog

## [0.4.0] - 2026-12-27

### Changed

- Laravel Rust 0.7 is required.

## [0.3.0] - 2026-12-22

### Changed

- Laravel Rust 0.5 is required.

## [0.2.1] - 2026-12-17

### Changed

- The documentation is in pages, in `docs/`, and the README is a short start. A test checks the code
  they show.

## [0.2.0] - 2026-12-16

### Changed

- Requires Laravel Rust 0.4. Applications on 0.3 stay on laravel-idempotency 0.1.

## [0.1.1] - 2026-12-10

- Tested on the Redis store and on the database store with SQLite, PostgreSQL and MySQL, besides
  the memory store.
- An icon in the README.

## [0.1.0] - 2026-12-10

- `Idempotent` middleware: keeps the first answer for an `Idempotency-Key` and gives it to every
  request with that key after it; `400`, `409` and `422` as the IETF draft says, as
  `application/problem+json`.
- Settings: `required`, `expires`, `running`, `store`, `scope`, `fingerprint`, `body_limit`.
