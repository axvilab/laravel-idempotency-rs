---
title: Sending requests
summary: How a client makes idempotency keys and what to do when a request fails.
order: 3
---

# Sending requests

Make one key for one thing the user does, and use it for every attempt at it:

```js
const key = crypto.randomUUID()

async function pay(attempts = 3) {
  try {
    return await fetch('/payments', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'Idempotency-Key': key },
      body: JSON.stringify({ amount: 10 }),
    })
  } catch (error) {
    if (attempts > 1) return pay(attempts - 1)
    throw error
  }
}
```

Make a new key when the user starts again, for example opens the form once more.

## What a key is

Any text up to 255 characters of plain ASCII. A UUID is a good one. Quotes around it, as the draft asks, may be there or not.

## When to send again

| What happened | What to do |
|---|---|
| no answer, or the connection broke | send it again with the same key |
| `5xx` | send it again with the same key: errors of the server aren't kept |
| `409` | the first request is still running: wait a little, then send it again |
| `422` about the key | the key was used for something else: this is a bug in the client |
| any other answer | it is the answer |
