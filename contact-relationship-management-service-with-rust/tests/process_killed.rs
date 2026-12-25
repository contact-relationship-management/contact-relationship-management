//! The real binary, killed in the middle of a request and started again (CRM-T343).
//!
//! A trigger holds the request at one exact point by waiting on a lock this test holds, so nothing
//! here depends on speed: the process is killed while it is known to be there.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};

use serial_test::serial;
use sqlx::PgPool;

use crate::wait;

/// The lock the trigger waits on.
const LOCK: i64 = 343_343;

/// A running server, killed with the test.
struct Server {
    child: Child,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    async fn start(url: &str) -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let child = Command::new(env!("CARGO_BIN_EXE_contact-relationship-management"))
            .arg("start")
            .env("APP_ENV", "development")
            .env("DB_URL", url)
            .env("BINDING", "127.0.0.1")
            .env("PORT", port.to_string())
            .env("CONTACT_RELATIONSHIP_MANAGEMENT_EVENT_TRANSPORT", "outbox")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the binary starts");
        let server = Self { child, port };
        wait::until("the server is ready", || async {
            exchange(
                port,
                "GET /_health/ready HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n"
                    .into(),
            )
            .await
            .is_some_and(|answer| answer.status == 200)
        })
        .await;
        server
    }
}

/// What the server answered.
struct Answer {
    status: u16,
    head: String,
}

impl Answer {
    fn has(&self, header: &str) -> bool {
        self.head
            .lines()
            .any(|line| line.to_lowercase().starts_with(&format!("{header}:")))
    }
}

/// Send one request and read to the end; `None` when the connection closes with no answer.
async fn exchange(port: u16, request: String) -> Option<Answer> {
    tokio::task::spawn_blocking(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
        stream.write_all(request.as_bytes()).ok()?;
        let mut answer = Vec::new();
        // A killed server resets the connection: what had come by then is what there is.
        let _ = stream.read_to_end(&mut answer);
        let answer = String::from_utf8_lossy(&answer).into_owned();
        let status = answer.split(' ').nth(1)?.parse().ok()?;
        let head = answer.split("\r\n\r\n").next()?.to_string();
        Some(Answer { status, head })
    })
    .await
    .unwrap()
}

/// `POST` a JSON body, with `headers` (each ending its line).
async fn post(port: u16, path: &str, headers: &str, body: &str) -> Option<Answer> {
    let length = body.len();
    let request = format!(
        "POST {path} HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/json\r\n\
         {headers}content-length: {length}\r\nconnection: close\r\n\r\n{body}"
    );
    exchange(port, request).await
}

/// Create the contact `person` under `key`.
async fn create(port: u16, key: String, person: String) -> Option<Answer> {
    let body = format!(r#"{{"person_ref":"{person}","display_name":"Killed"}}"#);
    post(
        port,
        "/api/contacts",
        &format!("idempotency-key: {key}\r\n"),
        &body,
    )
    .await
}

async fn run(pool: &PgPool, statement: &'static str) {
    sqlx::query(statement).execute(pool).await.unwrap();
}

async fn contacts(pool: &PgPool, person: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM contacts WHERE person_ref = $1")
        .bind(person)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn state(pool: &PgPool, key: &str) -> String {
    sqlx::query_scalar("SELECT state FROM idempotency_keys WHERE key = $1")
        .bind(key)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// The database connection waiting on the lock, if there is one.
async fn waiting(pool: &PgPool) -> Option<i32> {
    sqlx::query_scalar(
        // pg_locks spans the whole cluster. Only this test database owns the
        // backend we may stop, even when another suite uses the same lock key.
        "SELECT pid FROM pg_locks WHERE locktype = 'advisory' AND NOT granted AND objid::bigint = $1 \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .bind(LOCK)
    .fetch_optional(pool)
    .await
    .unwrap()
}

/// Start the server, send a request that `trigger` holds, kill the server there, and start it again.
async fn killed_at<F>(
    pool: &PgPool,
    url: &str,
    trigger: &'static str,
    request: impl FnOnce(u16) -> F,
) -> Server
where
    F: Future<Output = Option<Answer>> + Send + 'static,
{
    run(
        pool,
        "CREATE OR REPLACE FUNCTION crm_t343_hold() RETURNS trigger LANGUAGE plpgsql
         AS $$ BEGIN PERFORM pg_advisory_xact_lock(343343); RETURN NEW; END $$",
    )
    .await;
    run(pool, trigger).await;
    let mut hold = pool.acquire().await.unwrap();
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(LOCK)
        .execute(&mut *hold)
        .await
        .unwrap();

    let mut server = Server::start(url).await;
    let sent = tokio::spawn(request(server.port));
    wait::until("the request is held", || async {
        waiting(pool).await.is_some()
    })
    .await;
    // SIGKILL: no handler runs and nothing is tidied.
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    assert!(sent.await.unwrap().is_none(), "the caller got no answer");

    // Its statement waits on in the database, where it would finish once the lock is free. End it,
    // as the database does when it finds the client gone.
    let backend = waiting(pool).await.expect("the statement is still held");
    sqlx::query("SELECT pg_terminate_backend($1)")
        .bind(backend)
        .execute(pool)
        .await
        .unwrap();
    wait::until("the statement has ended", || async {
        waiting(pool).await.is_none()
    })
    .await;
    sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(LOCK)
        .execute(&mut *hold)
        .await
        .unwrap();
    run(pool, "DROP FUNCTION crm_t343_hold() CASCADE").await;
    Server::start(url).await
}

/// Make the key look as if it was claimed three minutes ago, past the time a request may take.
async fn age(pool: &PgPool, key: &str) {
    sqlx::query(
        "UPDATE idempotency_keys SET created_at = now() - interval '3 minutes' WHERE key = $1",
    )
    .bind(key)
    .execute(pool)
    .await
    .unwrap();
}

async fn database() -> (PgPool, String) {
    let url = std::env::var("DB_URL").expect("DB_URL names a PostgreSQL database");
    (PgPool::connect(&url).await.unwrap(), url)
}

/// Killed after the change is committed and before its answer is stored: the change stands, and a
/// retry is refused however late it comes, so it is made once.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_server_killed_after_the_commit_does_not_make_the_change_again() {
    let (pool, url) = database().await;
    let (key, person) = (
        format!("killed-{}", uuid::Uuid::new_v4()),
        format!("person:{}", uuid::Uuid::new_v4()),
    );
    let server = killed_at(
        &pool,
        &url,
        "CREATE TRIGGER crm_t343_hold BEFORE UPDATE ON idempotency_keys
         FOR EACH ROW WHEN (NEW.state = 'done') EXECUTE FUNCTION crm_t343_hold()",
        |port| create(port, key.clone(), person.clone()),
    )
    .await;
    assert_eq!(
        (
            contacts(&pool, &person).await,
            state(&pool, &key).await.as_str()
        ),
        (1, "committed")
    );

    let soon = create(server.port, key.clone(), person.clone())
        .await
        .unwrap();
    assert_eq!(
        (soon.status, soon.has("retry-after")),
        (409, true),
        "{}",
        soon.head
    );
    age(&pool, &key).await;
    let late = create(server.port, key.clone(), person.clone())
        .await
        .unwrap();
    assert_eq!(
        (late.status, late.has("retry-after")),
        (409, false),
        "{}",
        late.head
    );
    assert_eq!(contacts(&pool, &person).await, 1);
}

/// Killed before the change is committed: nothing was made, and a retry makes it once the first
/// request is past the time it may take.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_server_killed_before_the_commit_leaves_the_change_to_the_retry() {
    let (pool, url) = database().await;
    let (key, person) = (
        format!("killed-{}", uuid::Uuid::new_v4()),
        format!("person:{}", uuid::Uuid::new_v4()),
    );
    let server = killed_at(
        &pool,
        &url,
        "CREATE TRIGGER crm_t343_hold AFTER INSERT ON contacts
         FOR EACH ROW EXECUTE FUNCTION crm_t343_hold()",
        |port| create(port, key.clone(), person.clone()),
    )
    .await;
    assert_eq!(
        (
            contacts(&pool, &person).await,
            state(&pool, &key).await.as_str()
        ),
        (0, "in_progress")
    );

    let soon = create(server.port, key.clone(), person.clone())
        .await
        .unwrap();
    assert_eq!(
        (soon.status, soon.has("retry-after")),
        (409, true),
        "{}",
        soon.head
    );
    age(&pool, &key).await;
    let late = create(server.port, key.clone(), person.clone())
        .await
        .unwrap();
    assert_eq!(
        (late.status, late.has("idempotent-replayed")),
        (200, false),
        "{}",
        late.head
    );
    let again = create(server.port, key.clone(), person.clone())
        .await
        .unwrap();
    assert_eq!(
        (again.status, again.has("idempotent-replayed")),
        (200, true),
        "{}",
        again.head
    );
    assert_eq!(contacts(&pool, &person).await, 1);
}

/// The one delivery there is: its state, its attempts, and whether it is claimed (not yet due).
async fn delivery(pool: &PgPool) -> (String, i32, bool) {
    sqlx::query_as("SELECT status, attempts, next_attempt_at > now() FROM webhook_deliveries")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// The relay is killed after it tried a delivery and before it wrote down what came of it: the
/// delivery is kept, left alone while the dead run's claim stands, and tried again after that. The
/// receiver's name does not resolve, so nothing is sent anywhere.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_relay_killed_in_a_delivery_leaves_it_to_a_later_run() {
    const RELAY: &str = "/api/webhook-subscriptions/relay";
    let (pool, url) = database().await;
    run(&pool, "DELETE FROM webhook_deliveries").await;
    run(&pool, "DELETE FROM webhook_subscriptions").await;
    {
        let server = Server::start(&url).await;
        let wanted = r#"{"url":"https://crm-t343.example/hook","events":["contact.*"]}"#;
        let made = post(server.port, "/api/webhook-subscriptions", "", wanted)
            .await
            .unwrap();
        assert_eq!(made.status, 200, "{}", made.head);
        let key = format!("killed-{}", uuid::Uuid::new_v4());
        let person = format!("person:{}", uuid::Uuid::new_v4());
        assert_eq!(create(server.port, key, person).await.unwrap().status, 200);
    }
    let server = killed_at(
        &pool,
        &url,
        "CREATE TRIGGER crm_t343_hold BEFORE UPDATE ON webhook_deliveries
         FOR EACH ROW WHEN (NEW.attempts > OLD.attempts) EXECUTE FUNCTION crm_t343_hold()",
        |port| post(port, RELAY, "", ""),
    )
    .await;
    assert_eq!(
        delivery(&pool).await,
        ("pending".to_string(), 0, true),
        "kept, and claimed"
    );

    assert_eq!(post(server.port, RELAY, "", "").await.unwrap().status, 200);
    assert_eq!(
        delivery(&pool).await,
        ("pending".to_string(), 0, true),
        "left alone"
    );
    run(
        &pool,
        "UPDATE webhook_deliveries SET next_attempt_at = now() - interval '1 second'",
    )
    .await;
    assert_eq!(post(server.port, RELAY, "", "").await.unwrap().status, 200);
    assert_eq!(
        delivery(&pool).await,
        ("pending".to_string(), 1, true),
        "tried once more"
    );
}
