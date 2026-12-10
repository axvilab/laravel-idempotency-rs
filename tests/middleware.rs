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

/// Where the cache keeps keys and answers in a test.
enum Store {
    Memory,
    Database(Box<laravel::config::database::ConnectionConfig>),
    #[cfg_attr(not(feature = "redis"), allow(dead_code))]
    Redis(String),
}

static PREFIX: AtomicUsize = AtomicUsize::new(0);

/// An application whose cache is `store`, under a prefix of its own, with the routes the tests send to.
async fn app(store: Store) -> Application {
    let prefix = format!(
        "idempotency-test-{}-{}-",
        std::process::id(),
        PREFIX.fetch_add(1, Ordering::SeqCst)
    );
    let (kind, database) = match &store {
        Store::Memory => ("memory", None),
        Store::Database(connection) => ("database", Some((**connection).clone())),
        Store::Redis(_) => ("redis", None),
    };
    let redis = match store {
        Store::Redis(url) => Some(url),
        _ => None,
    };
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("CACHE_STORE", kind)])
        .with_config(move |config, _| {
            config.cache.prefix = prefix;
            if let Some(connection) = database {
                config.database.default = "app".into();
                config.database.add_connection("app", connection);
            }
            #[cfg(feature = "redis")]
            if let Some(url) = redis {
                use laravel::config::redis::ConnectionConfig;
                config
                    .redis
                    .add_connection("default", ConnectionConfig::new(url.clone()));
                config.redis.add_connection("cache", ConnectionConfig::new(url));
            }
            #[cfg(not(feature = "redis"))]
            let _ = redis;
        })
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
        .create();
    if kind == "database" {
        create_tables(&app).await;
    }
    app
}

/// The database store's tables, once per database.
async fn create_tables(app: &Application) {
    use laravel::db::{AssertSqlSafe, DatabaseManager, Driver};
    let connection = app
        .resolve::<DatabaseManager>()
        .await
        .default_connection()
        .expect("the test database");
    let (key, value, time) = match connection.driver() {
        Driver::MySql | Driver::MariaDb => ("`key`", "`value` MEDIUMTEXT", "DATETIME(6)"),
        _ => ("\"key\"", "\"value\" TEXT", "TIMESTAMP(6)"),
    };
    for sql in [
        format!(
            "CREATE TABLE IF NOT EXISTS cache ({key} VARCHAR(255) NOT NULL PRIMARY KEY, {value} NOT NULL, expiration {time} NOT NULL)"
        ),
        format!(
            "CREATE TABLE IF NOT EXISTS cache_locks ({key} VARCHAR(255) NOT NULL PRIMARY KEY, owner VARCHAR(255) NOT NULL, expiration {time} NOT NULL)"
        ),
    ] {
        // Tests running at once may race to create them; one wins.
        let _ = connection.query(AssertSqlSafe(sql)).statement().await;
    }
}

/// Each scenario on each store: memory, SQLite, and, with their features and the servers in
/// `IDEMPOTENCY_TEST_POSTGRES_URL`, `IDEMPOTENCY_TEST_MYSQL_URL` and `IDEMPOTENCY_TEST_REDIS_URL`,
/// PostgreSQL, MySQL and Redis.
macro_rules! on_each_store {
    ($($scenario:ident),* $(,)?) => {
        mod memory { $( #[tokio::test] async fn $scenario() { super::$scenario(super::app(super::Store::Memory).await).await } )* }
        mod sqlite {
            $( #[tokio::test] async fn $scenario() {
                let directory = std::env::temp_dir().join(format!("idempotency-{}-{}", std::process::id(), stringify!($scenario)));
                let _ = std::fs::remove_file(&directory);
                let mut connection = laravel::config::database::ConnectionConfig::new(format!("sqlite://{}?mode=rwc", directory.display()));
                connection.max_connections = 1;
                super::$scenario(super::app(super::Store::Database(Box::new(connection))).await).await;
                let _ = std::fs::remove_file(&directory);
            } )*
        }
        #[cfg(feature = "postgres")]
        mod postgres { $( #[tokio::test] async fn $scenario() {
            let url = std::env::var("IDEMPOTENCY_TEST_POSTGRES_URL").expect("IDEMPOTENCY_TEST_POSTGRES_URL");
            super::$scenario(super::app(super::Store::Database(Box::new(laravel::config::database::ConnectionConfig::new(url)))).await).await
        } )* }
        #[cfg(feature = "mysql")]
        mod mysql { $( #[tokio::test] async fn $scenario() {
            let url = std::env::var("IDEMPOTENCY_TEST_MYSQL_URL").expect("IDEMPOTENCY_TEST_MYSQL_URL");
            super::$scenario(super::app(super::Store::Database(Box::new(laravel::config::database::ConnectionConfig::new(url)))).await).await
        } )* }
        #[cfg(feature = "redis")]
        mod redis { $( #[tokio::test] async fn $scenario() {
            let url = std::env::var("IDEMPOTENCY_TEST_REDIS_URL").expect("IDEMPOTENCY_TEST_REDIS_URL");
            super::$scenario(super::app(super::Store::Redis(url)).await).await
        } )* }
    };
}

on_each_store!(
    a_repeated_request_gets_the_first_answer,
    the_same_key_with_another_body_is_refused,
    a_key_is_optional_unless_required,
    a_key_is_the_callers_own_unless_global,
    a_server_error_is_not_kept,
    a_key_still_running_is_a_conflict,
);

async fn a_repeated_request_gets_the_first_answer(app: Application) {
    let first = app
        .post("/api/payments")
        .header("Idempotency-Key", "\"pay-1\"")
        .json(serde_json::json!({ "amount": 500 }))
        .await;
    first.assert_status(201);
    let text = first.text().clone();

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

async fn the_same_key_with_another_body_is_refused(app: Application) {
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

async fn a_key_is_optional_unless_required(app: Application) {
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

async fn a_key_is_the_callers_own_unless_global(app: Application) {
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

async fn a_server_error_is_not_kept(app: Application) {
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

async fn a_key_still_running_is_a_conflict(app: Application) {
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
