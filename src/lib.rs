//! Idempotency keys for Laravel Rust.
//!
//! A client that sends a `POST` with an `Idempotency-Key` header and sends it again, because the
//! connection dropped before the answer came, gets the first answer back: the handler runs once.
//!
//! ```no_run
//! use laravel::prelude::*;
//! use laravel_idempotency::Idempotent;
//!
//! # fn routes(route: &mut laravel::routing::Router) {
//! # async fn pay() -> &'static str { "paid" }
//! route.post("/payments", pay).middleware(Idempotent::new().required());
//! # }
//! ```
//!
//! The answers follow the IETF draft *The Idempotency-Key HTTP Header Field*: a missing key where
//! one is required is a `400`, a key used again with another body a `422`, and a key whose first
//! request is still running a `409`.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http_body::Body as _;
use laravel::axum::body::Body;
use laravel::http::{HeaderValue, Method, Middleware, Next, Request, Response, StatusCode, header};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The header a client names its key in.
pub const KEY_HEADER: &str = "idempotency-key";

/// The header on an answer given again, `true`.
pub const REPLAYED_HEADER: &str = "idempotent-replayed";

/// The longest key taken, in bytes.
const KEY_LIMIT: usize = 255;

/// Middleware that runs a request with an idempotency key once and gives the same answer to every
/// request with that key after it.
#[derive(Clone, Debug)]
#[must_use]
pub struct Idempotent {
    required: bool,
    expires: Duration,
    running: Duration,
    store: Option<String>,
    scope: Scope,
    fingerprint: Fingerprint,
    body_limit: u64,
}

/// Whose keys a key is told apart from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Scope {
    /// The caller's own: a key is matched only with requests that carry the same
    /// `Authorization` header, or the same session cookie.
    #[default]
    Caller,
    /// Everyone's: a key is matched with any request to the same route.
    Global,
}

/// How a request's body is compared with the first one's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fingerprint {
    /// By its content: the same key with another body is a `422`. A JSON body is compared by
    /// its values, so the order of its keys and its spacing don't matter.
    #[default]
    Body,
    /// Not at all: the same key gets the first answer whatever its body.
    None,
}

impl Default for Idempotent {
    fn default() -> Self {
        Self::new()
    }
}

impl Idempotent {
    /// Keys are optional, kept a day, per caller, and compared by body.
    pub const fn new() -> Self {
        Self {
            required: false,
            expires: Duration::from_hours(24),
            running: Duration::from_secs(60),
            store: None,
            scope: Scope::Caller,
            fingerprint: Fingerprint::Body,
            body_limit: 1024 * 1024,
        }
    }

    /// A request without a key is refused with a `400`, instead of running as usual.
    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// How long an answer is kept for its key.
    pub const fn expires(mut self, expires: Duration) -> Self {
        self.expires = expires;
        self
    }

    /// How long a first request may run before a request with its key may run in its place.
    pub const fn running(mut self, running: Duration) -> Self {
        self.running = running;
        self
    }

    /// The cache store that keeps keys and answers; the default store otherwise.
    pub fn store(mut self, name: impl Into<String>) -> Self {
        self.store = Some(name.into());
        self
    }

    /// Whose keys a key is told apart from.
    pub const fn scope(mut self, scope: Scope) -> Self {
        self.scope = scope;
        self
    }

    /// How a request's body is compared with the first one's.
    pub const fn fingerprint(mut self, fingerprint: Fingerprint) -> Self {
        self.fingerprint = fingerprint;
        self
    }

    /// The largest request or answer body kept, in bytes; 1 MiB by default. A larger answer is
    /// given once and not kept, so a request with its key runs again.
    pub const fn body_limit(mut self, bytes: u64) -> Self {
        self.body_limit = bytes;
        self
    }

    fn cache(&self) -> laravel::Result<laravel::cache::Repository> {
        match &self.store {
            Some(name) => laravel::cache::store(name),
            None => laravel::cache::store(&laravel::config().cache.default),
        }
    }
}

/// An answer kept for its key.
#[derive(Serialize, Deserialize)]
struct Kept {
    fingerprint: String,
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Middleware for Idempotent {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if !matches!(*request.method(), Method::POST | Method::PATCH) {
            return Ok(next.run(request).await);
        }
        let Some(key) = request.header(KEY_HEADER).map(parse_key) else {
            if self.required {
                return Ok(problem(
                    StatusCode::BAD_REQUEST,
                    "An Idempotency-Key header is required",
                ));
            }
            return Ok(next.run(request).await);
        };
        let Some(key) = key else {
            return Ok(problem(
                StatusCode::BAD_REQUEST,
                "The Idempotency-Key header is not a valid key",
            ));
        };

        let (request, body) = read_body(request, self.body_limit).await?;
        let Some(body) = body else {
            return Ok(problem(
                StatusCode::PAYLOAD_TOO_LARGE,
                "The request is too large to be idempotent",
            ));
        };
        let fingerprint = match self.fingerprint {
            Fingerprint::Body => fingerprint(&request, &body),
            Fingerprint::None => String::new(),
        };
        let name = self.name(&request, &key);
        let cache = self.cache()?;

        if let Some(kept) = cache.get::<Kept>(&format!("idempotency:{name}")).await? {
            return replay(kept, &fingerprint);
        }
        let lock = cache.lock(&format!("idempotency-running:{name}"), self.running);
        if !lock.acquire().await? {
            // The first request may have finished in between.
            if let Some(kept) = cache.get::<Kept>(&format!("idempotency:{name}")).await? {
                return replay(kept, &fingerprint);
            }
            return Ok(problem(
                StatusCode::CONFLICT,
                "A request with this Idempotency-Key is still being processed",
            ));
        }

        let response = next.run(rebuild(request, body)).await;
        let result = self.keep(&cache, &name, fingerprint, response).await;
        lock.release().await?;
        result
    }
}

impl Idempotent {
    /// The key's name in the cache: the caller, the route and the key, hashed.
    fn name(&self, request: &Request, key: &str) -> String {
        let mut hash = Sha256::new();
        if self.scope == Scope::Caller {
            let caller = request
                .header(header::AUTHORIZATION)
                .or_else(|| request.header(header::COOKIE))
                .unwrap_or("");
            hash.update(caller.as_bytes());
        }
        hash.update([0]);
        hash.update(request.method().as_str().as_bytes());
        hash.update([0]);
        hash.update(request.path().as_bytes());
        hash.update([0]);
        hash.update(key.as_bytes());
        hex::encode(hash.finalize())
    }

    /// Keep `response` for the key, unless it is a server error or too large, and give it.
    async fn keep(
        &self,
        cache: &laravel::cache::Repository,
        name: &str,
        fingerprint: String,
        response: Response,
    ) -> laravel::Result<Response> {
        let in_memory = response
            .body()
            .size_hint()
            .exact()
            .is_some_and(|length| length <= self.body_limit);
        if response.status().is_server_error() || !in_memory {
            return Ok(response);
        }
        let (parts, body) = response.into_http().into_parts();
        let bytes = http_body_util_collect(body).await?;
        let kept = Kept {
            fingerprint,
            status: parts.status.as_u16(),
            headers: parts
                .headers
                .iter()
                .filter(|(name, _)| *name != header::SET_COOKIE)
                .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_owned())))
                .collect(),
            body: STANDARD.encode(&bytes),
        };
        cache.put(&format!("idempotency:{name}"), &kept, self.expires).await?;
        Ok(Response::from_http(laravel::axum::http::Response::from_parts(
            parts,
            Body::from(bytes),
        )))
    }
}

/// The key a header holds: a structured-field string (`"abc"`) or, as many clients send it, the
/// bare value. `None` when it is empty, too long, or not printable ASCII.
fn parse_key(value: &str) -> Option<String> {
    let value = value.trim();
    let key = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value);
    let valid = !key.is_empty() && key.len() <= KEY_LIMIT && key.bytes().all(|byte| (0x20..0x7f).contains(&byte));
    valid.then(|| key.to_owned())
}

/// The request's body, read whole, and the request to pass on; `None` for a body over `limit`.
async fn read_body(request: Request, limit: u64) -> laravel::Result<(Request, Option<Vec<u8>>)> {
    let (parts, body) = request.into_http().into_parts();
    if body.size_hint().lower() > limit {
        let request = Request::from_http(laravel::axum::http::Request::from_parts(parts, body));
        return Ok((request, None));
    }
    let bytes = http_body_util_collect(body).await?;
    let request = Request::from_http(laravel::axum::http::Request::from_parts(
        parts,
        Body::from(bytes.clone()),
    ));
    if bytes.len() as u64 > limit {
        return Ok((request, None));
    }
    Ok((request, Some(bytes)))
}

/// `request` again, with the body read from it.
fn rebuild(request: Request, body: Vec<u8>) -> Request {
    let (parts, _) = request.into_http().into_parts();
    Request::from_http(laravel::axum::http::Request::from_parts(parts, Body::from(body)))
}

async fn http_body_util_collect(body: Body) -> laravel::Result<Vec<u8>> {
    let bytes = laravel::axum::body::to_bytes(body, usize::MAX)
        .await
        .map_err(|error| laravel::Error::msg(format!("can't read a body: {error}")))?;
    Ok(bytes.to_vec())
}

/// The body's fingerprint: its JSON values when it is JSON, its bytes otherwise.
fn fingerprint(request: &Request, body: &[u8]) -> String {
    let json = request
        .header(header::CONTENT_TYPE)
        .is_some_and(|kind| kind.starts_with("application/json") || kind.contains("+json"));
    let canonical = json
        .then(|| serde_json::from_slice::<serde_json::Value>(body).ok())
        .flatten()
        .and_then(|value| serde_json::to_vec(&sorted(value)).ok());
    hex::encode(Sha256::digest(canonical.as_deref().unwrap_or(body)))
}

/// `value` with every object's keys in order, so two orders of the same keys read the same.
fn sorted(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut entries: Vec<_> = map.into_iter().map(|(key, value)| (key, sorted(value))).collect();
            entries.sort_by(|(a, _), (b, _)| a.cmp(b));
            serde_json::Value::Object(entries.into_iter().collect())
        }
        serde_json::Value::Array(items) => serde_json::Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// The kept answer, or a `422` when the body differs from the first request's.
fn replay(kept: Kept, fingerprint: &str) -> laravel::Result<Response> {
    if kept.fingerprint != fingerprint {
        return Ok(problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "This Idempotency-Key was used with another request",
        ));
    }
    let body = STANDARD
        .decode(kept.body)
        .map_err(|error| laravel::Error::msg(format!("a kept answer can't be read: {error}")))?;
    let mut response = laravel::axum::http::Response::new(Body::from(body));
    *response.status_mut() = StatusCode::from_u16(kept.status)?;
    for (name, value) in kept.headers {
        if let (Ok(name), Ok(value)) = (header::HeaderName::try_from(name), HeaderValue::try_from(value)) {
            response.headers_mut().append(name, value);
        }
    }
    response
        .headers_mut()
        .insert(REPLAYED_HEADER, HeaderValue::from_static("true"));
    Ok(Response::from_http(response))
}

/// A problem details answer (RFC 9457).
fn problem(status: StatusCode, title: &str) -> Response {
    let body = serde_json::json!({ "type": "about:blank", "title": title, "status": status.as_u16() });
    let mut response = laravel::axum::http::Response::new(Body::from(body.to_string()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    Response::from_http(response)
}
