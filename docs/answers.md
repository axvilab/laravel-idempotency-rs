---
title: Answers
summary: Which status a request with an idempotency key gets, and what is kept of the first answer.
order: 5
---

# Answers

| The request | The answer |
|---|---|
| a new key | the handler's own |
| a key seen before, with the same body | the first answer again, with `Idempotent-Replayed: true` |
| a key seen before, with another body | `422` |
| a key whose first request is still running | `409` |
| no key where it is required, or one that isn't a valid key | `400` |
| a key with a body over the limit | `413` |

The refusals are `application/problem+json`, so a client can tell them from your own errors.

## What is kept

The status, the headers and the body of the first answer. `Set-Cookie` isn't kept, so nobody gets another session's
cookie.

Errors of the server, `5xx`, aren't kept either: the client may try again and the handler runs. Other errors are kept.
A payment refused with `402` stays refused for that key.

## The same body

A JSON body is compared by its values, so the order of its keys and the spaces between them don't matter. Any other body is
compared byte by byte.

## What it doesn't do

The middleware repeats an answer. It can't undo half of a handler that failed. Keep what belongs together in a database
transaction, as you would without it.
