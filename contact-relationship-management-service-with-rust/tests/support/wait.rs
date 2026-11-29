//! The one place a test waits (CRM-T347). A test waits on a state it can read, with a deadline, and
//! never for a fixed time: `tests/no_fixed_pause.rs` fails a test source that calls `sleep`.

use std::future::Future;
use std::time::{Duration, Instant};

/// Polls `check` until it is true, and panics with `what` if it is not true within ten seconds.
pub async fn until<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check().await {
        assert!(Instant::now() < deadline, "gave up waiting: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
