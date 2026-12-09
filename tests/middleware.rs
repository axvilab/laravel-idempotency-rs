//! A request with an idempotency key runs once; requests with its key after it get its answer.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use laravel::http::{Request, StatusCode};
use laravel::testing::prelude::*;
use laravel_idempotency::{Fingerprint, Idempotent, Scope};

static PAID: AtomicUsize = AtomicUsize::new(0);
static FAILED: AtomicUsize = AtomicUsize::new(0);
static SLOW: AtomicUsize = AtomicUsize::new(0);

/// A payment: a new number each time it runs.
async fn pay(request: Request) -> (StatusCode, String) {
    let _ = request;
    let number = PAID.fetch_add(1, Ordering::SeqCst) + 1;
    (StatusCode::CREATED, format!("payment {number}"))
}

async fn fail() -> (StatusCode, String) {
    let number = FAILED.fetch_add(1, Ordering::SeqCst) + 1;
    (StatusCode::INTERNAL_SERVER_ERROR, format!("failure {number}"))
}

async fn slow() -> String {
    let number = SLOW.fetch_add(1, Ordering::SeqCst) + 1;
    tokio::time::sleep(Duration::from_millis(400)).await;
    format!("slow {number}")
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.post("/payments", pay).middleware(Idempotent::new());
                route.post("/required", pay).middleware(Idempotent::new().required());
                route
                    .post("/global", pay)
                    .middleware(Idempotent::new().scope(Scope::Global));
                route
                    .post("/any-body", pay)
                    .middleware(Idempotent::new().fingerprint(Fingerprint::None));
                route.post("/failing", fail).middleware(Idempotent::new());
                route.post("/slow", slow).middleware(Idempotent::new());
            });
        })
        .create()
}

#[tokio::test]
async fn a_repeated_request_gets_the_first_answer() {
    let app = app();
    let first = app
        .post("/api/payments")
        .header("Idempotency-Key", "\"pay-1\"")
        .json(serde_json::json!({ "amount": 500 }))
        .await;
    first.assert_status(201);
    let text = first.text().to_owned();

    let again = app
        .post("/api/payments")
        .header("Idempotency-Key", "\"pay-1\"")
        .json(serde_json::json!({ "amount": 500 }))
        .await;
    again.assert_status(201).assert_header("idempotent-replayed", "true");
    assert_eq!(again.text(), text, "the same answer, not a second payment");

    let other = app
        .post("/api/payments")
        .header("Idempotency-Key", "pay-2")
        .json(serde_json::json!({ "amount": 500 }))
        .await;
    other.assert_status(201);
    assert_ne!(other.text(), text, "another key runs again");
}

#[tokio::test]
async fn the_same_key_with_another_body_is_refused() {
    let app = app();
    app.post("/api/payments")
        .header("Idempotency-Key", "body-1")
        .json(serde_json::json!({ "amount": 500, "currency": "UAH" }))
        .await
        .assert_status(201);

    // The same values in another order are the same request.
    app.post("/api/payments")
        .header("Idempotency-Key", "body-1")
        .json(serde_json::json!({ "currency": "UAH", "amount": 500 }))
        .await
        .assert_status(201)
        .assert_header("idempotent-replayed", "true");

    app.post("/api/payments")
        .header("Idempotency-Key", "body-1")
        .json(serde_json::json!({ "amount": 900, "currency": "UAH" }))
        .await
        .assert_status(422)
        .assert_header("content-type", "application/problem+json");

    // Unless bodies aren't compared.
    app.post("/api/any-body")
        .header("Idempotency-Key", "body-2")
        .json(serde_json::json!({ "amount": 1 }))
        .await
        .assert_status(201);
    app.post("/api/any-body")
        .header("Idempotency-Key", "body-2")
        .json(serde_json::json!({ "amount": 2 }))
        .await
        .assert_status(201)
        .assert_header("idempotent-replayed", "true");
}

#[tokio::test]
async fn a_key_is_optional_unless_required() {
    let app = app();
    app.post("/api/payments")
        .json(serde_json::json!({}))
        .await
        .assert_status(201);
    app.post("/api/required")
        .json(serde_json::json!({}))
        .await
        .assert_status(400)
        .assert_header("content-type", "application/problem+json");
    app.post("/api/required")
        .header("Idempotency-Key", "\"\"")
        .json(serde_json::json!({}))
        .await
        .assert_status(400);
}

#[tokio::test]
async fn a_key_is_the_callers_own_unless_global() {
    let app = app();
    let alice = app
        .post("/api/payments")
        .header("Authorization", "Bearer alice")
        .header("Idempotency-Key", "shared")
        .json(serde_json::json!({}))
        .await;
    let bob = app
        .post("/api/payments")
        .header("Authorization", "Bearer bob")
        .header("Idempotency-Key", "shared")
        .json(serde_json::json!({}))
        .await;
    assert!(
        bob.header("idempotent-replayed").is_none(),
        "Bob doesn't get Alice's answer"
    );
    assert_ne!(alice.text(), bob.text());

    app.post("/api/global")
        .header("Authorization", "Bearer alice")
        .header("Idempotency-Key", "everyone")
        .json(serde_json::json!({}))
        .await
        .assert_status(201);
    app.post("/api/global")
        .header("Authorization", "Bearer bob")
        .header("Idempotency-Key", "everyone")
        .json(serde_json::json!({}))
        .await
        .assert_header("idempotent-replayed", "true");
}

#[tokio::test]
async fn a_server_error_is_not_kept() {
    let app = app();
    let first = app
        .post("/api/failing")
        .header("Idempotency-Key", "fail-1")
        .json(serde_json::json!({}))
        .await;
    let again = app
        .post("/api/failing")
        .header("Idempotency-Key", "fail-1")
        .json(serde_json::json!({}))
        .await;
    first.assert_status(500);
    again.assert_status(500);
    assert!(
        again.header("idempotent-replayed").is_none(),
        "a failure may be tried again"
    );
}

#[tokio::test]
async fn a_key_still_running_is_a_conflict() {
    let app = app();
    let first = app
        .post("/api/slow")
        .header("Idempotency-Key", "slow-1")
        .json(serde_json::json!({}));
    let second = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        app.post("/api/slow")
            .header("Idempotency-Key", "slow-1")
            .json(serde_json::json!({}))
            .await
    };
    let (first, second) = tokio::join!(first, second);
    first.assert_ok();
    second.assert_status(409);

    // Once it finished, its answer comes back.
    app.post("/api/slow")
        .header("Idempotency-Key", "slow-1")
        .json(serde_json::json!({}))
        .await
        .assert_ok()
        .assert_header("idempotent-replayed", "true");
}
