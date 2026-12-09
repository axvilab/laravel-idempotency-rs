# Changelog

## [0.1.0] - 2026-12-10

- `Idempotent` middleware: keeps the first answer for an `Idempotency-Key` and gives it to every
  request with that key after it; `400`, `409` and `422` as the IETF draft says, as
  `application/problem+json`.
- Settings: `required`, `expires`, `running`, `store`, `scope`, `fingerprint`, `body_limit`.
