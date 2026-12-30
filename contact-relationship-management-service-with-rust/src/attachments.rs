//! Where attached files live (CRM-R42): a directory on disk, and the scan hook run on each upload.
//!
//! A file is written under a name made of a random id, never of the name the person gave it, so a
//! name cannot reach outside the directory. It is written to `incoming/` first, scanned there when a
//! scan command is configured, and only then moved into place; one that is infected, or that could
//! not be scanned, is deleted and never becomes visible.

use std::path::{Path, PathBuf};
use std::time::Duration;

use uuid::Uuid;

use crate::arith::Tally;

/// How long a scan may take.
const SCAN_TIMEOUT: Duration = Duration::from_secs(60);

/// Why a file was not stored.
#[derive(Debug)]
pub enum StoreError {
    /// The scan found something.
    Infected,
    /// The scan could not run or did not finish; the file is refused rather than trusted.
    ScanFailed(String),
    /// The disk refused.
    Io(std::io::Error),
}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

fn place(dir: &Path, key: Uuid) -> PathBuf {
    let name = key.to_string();
    let shard: String = name.chars().take(2).collect();
    dir.join(shard).join(name)
}

/// Run the scan command on `path`: exit 0 is clean, 1 is infected, anything else is a failure.
async fn scan(command: &str, path: &Path) -> Result<(), StoreError> {
    let mut parts = command.split_whitespace();
    let Some(program) = parts.next() else {
        return Ok(());
    };
    let run = tokio::process::Command::new(program)
        .args(parts)
        .arg(path)
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(SCAN_TIMEOUT, run).await {
        Err(_) => Err(StoreError::ScanFailed("the scan timed out".to_string())),
        Ok(Err(error)) => Err(StoreError::ScanFailed(format!(
            "the scan could not start: {error}"
        ))),
        Ok(Ok(output)) => match output.status.code() {
            Some(0_i32) => Ok(()),
            Some(1_i32) => Err(StoreError::Infected),
            other => Err(StoreError::ScanFailed(format!(
                "the scan answered {}",
                other.map_or_else(|| "with a signal".to_string(), |c| c.to_string())
            ))),
        },
    }
}

/// Store `bytes` under `key`, scanning first when `scanner` is set, then sealing at rest with the
/// active field-encryption keyring when one is configured (CRM-T279, CRM-R102).
///
/// # Errors
///
/// [`StoreError`]: nothing is left on disk in any of those cases.
pub async fn put(
    dir: &Path,
    key: Uuid,
    bytes: &[u8],
    scanner: Option<&str>,
) -> Result<(), StoreError> {
    let incoming = dir.join("incoming");
    tokio::fs::create_dir_all(&incoming).await?;
    let staged = incoming.join(key.to_string());
    tokio::fs::write(&staged, bytes).await?;
    if let Some(command) = scanner
        && let Err(error) = scan(command, &staged).await
    {
        let _ = tokio::fs::remove_file(&staged).await;
        return Err(error);
    }
    if let Some(ring) = crate::crypto::current() {
        let sealed = match ring.seal_bytes(bytes) {
            Ok(data) => data,
            Err(error) => {
                let _ = tokio::fs::remove_file(&staged).await;
                return Err(StoreError::Io(std::io::Error::other(error)));
            }
        };
        if let Err(error) = tokio::fs::write(&staged, &sealed).await {
            let _ = tokio::fs::remove_file(&staged).await;
            return Err(error.into());
        }
    }
    let target = place(dir, key);
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    if let Err(error) = tokio::fs::rename(&staged, &target).await {
        let _ = tokio::fs::remove_file(&staged).await;
        return Err(error.into());
    }
    Ok(())
}

/// Read a stored file, opening its envelope when sealed at rest (CRM-T279, CRM-R102).
///
/// # Errors
///
/// When the file is missing, unreadable, sealed under an unavailable key, or tampered with.
pub async fn get(dir: &Path, key: Uuid) -> std::io::Result<Vec<u8>> {
    let raw = tokio::fs::read(place(dir, key)).await?;
    crate::crypto::open_bytes(&raw)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

/// Re-seal a stored file under `ring`'s active key if it is legacy plaintext or under an older key.
/// Returns `Ok(true)` if the file was rewritten, `Ok(false)` if it was already under the active key.
///
/// # Errors
///
/// When the file cannot be read, opened, sealed, or replaced atomically.
pub async fn rotate_file(
    dir: &Path,
    key: Uuid,
    ring: &crate::crypto::Keyring,
) -> Result<bool, String> {
    let target = place(dir, key);
    let raw = tokio::fs::read(&target)
        .await
        .map_err(|e| format!("attachment {key}: {e}"))?;
    if !ring.bytes_need_rotation(&raw) {
        return Ok(false);
    }
    let plain = ring
        .open_bytes(&raw)
        .map_err(|e| format!("attachment {key}: {e}"))?;
    let sealed = ring
        .seal_bytes(&plain)
        .map_err(|e| format!("attachment {key}: {e}"))?;
    let incoming = dir.join("incoming");
    tokio::fs::create_dir_all(&incoming)
        .await
        .map_err(|e| format!("attachment {key}: {e}"))?;
    let staged = incoming.join(Uuid::new_v4().to_string());
    tokio::fs::write(&staged, &sealed)
        .await
        .map_err(|e| format!("attachment {key}: {e}"))?;
    if let Err(error) = tokio::fs::rename(&staged, &target).await {
        let _ = tokio::fs::remove_file(&staged).await;
        return Err(format!("attachment {key}: {error}"));
    }
    Ok(true)
}

/// Delete a stored file; a file already gone is not an error.
///
/// # Errors
///
/// When the disk refuses, or the directory the file was stored in is not there: that is a volume
/// that is not mounted, not a file that is gone.
pub async fn remove(dir: &Path, key: Uuid) -> std::io::Result<()> {
    let path = place(dir, key);
    match tokio::fs::remove_file(&path).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match path.parent() {
                // The directory of a stored file is never removed.
                Some(shard) if tokio::fs::try_exists(shard).await? => Ok(()),
                _ => Err(error),
            }
        }
        other => other,
    }
}

/// Remove the files queued under `keys` and take those removed off the queue (CRM-T325). Returns
/// how many are still queued.
pub async fn remove_queued(pool: &sqlx::PgPool, dir: &Path, keys: &[Uuid]) -> usize {
    let mut left = 0_usize;
    for key in keys {
        if let Err(error) = remove(dir, *key).await {
            tracing::error!(%error, %key, "attachment file not removed; it stays queued");
            left = left.tally(1);
        } else if let Err(error) = sqlx::query!(
            "DELETE FROM attachment_removals WHERE storage_key = $1",
            key
        )
        .execute(pool)
        .await
        {
            // The file is gone; the next retry finds that and clears the row.
            tracing::warn!(%error, %key, "attachment removal not cleared from the queue");
        }
    }
    left
}

/// Try again every removal still queued. Returns how many are still queued.
///
/// # Errors
///
/// When the queue cannot be read.
pub async fn retry_removals(pool: &sqlx::PgPool, dir: &Path) -> Result<usize, sqlx::Error> {
    let keys = sqlx::query_scalar!(
        "SELECT storage_key FROM attachment_removals ORDER BY queued_at, storage_key"
    )
    .fetch_all(pool)
    .await?;
    Ok(remove_queued(pool, dir, &keys).await)
}

/// Files in the attachment directory that nothing names (CRM-T325): no attachment row and no queued
/// removal. An upload writes its file before it commits its row, so a process stopped between the two,
/// or a removal lost before the queue existed, leaves one behind.
#[derive(Debug, Default)]
pub struct Orphans {
    /// Stored files (`<dir>/<2 characters>/<key>`) no row names.
    pub stored: Vec<Uuid>,
    /// Files left in `incoming/`, where an upload waits for its scan.
    pub incoming: Vec<Uuid>,
    /// Stored files a row does name: none at all while some are orphans suggests the directory and
    /// the database are not a pair.
    pub named: usize,
}

/// The keys of the files directly in `dir` modified before `cutoff`; a name that is not a key is
/// left alone.
async fn keys_in(dir: &Path, cutoff: std::time::SystemTime) -> std::io::Result<Vec<Uuid>> {
    let mut keys = Vec::new();
    let mut entries = tokio::fs::read_dir(dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let meta = entry.metadata().await?;
        if !meta.is_file() || meta.modified()? >= cutoff {
            continue;
        }
        if let Some(key) = entry
            .file_name()
            .to_str()
            .and_then(|n| Uuid::parse_str(n).ok())
        {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// Find the files in `dir` older than `older_than` that nothing names. A younger file may belong to
/// an upload still under way, so it is never counted.
///
/// # Errors
///
/// When the directory cannot be read or the database refuses the query.
pub async fn find_orphans(
    pool: &sqlx::PgPool,
    dir: &Path,
    older_than: Duration,
) -> std::io::Result<Orphans> {
    let cutoff = std::time::SystemTime::now()
        .checked_sub(older_than)
        .ok_or_else(|| std::io::Error::other("the age is longer than the clock reaches back"))?;
    let mut on_disk = Vec::new();
    let mut entries = tokio::fs::read_dir(dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        let is_shard = name
            .to_str()
            .is_some_and(|n| n.len() == 2 && n.bytes().all(|b| b.is_ascii_hexdigit()));
        if is_shard && entry.metadata().await?.is_dir() {
            on_disk.extend(keys_in(&entry.path(), cutoff).await?);
        }
    }
    let incoming = dir.join("incoming");
    let staged = if tokio::fs::try_exists(&incoming).await? {
        keys_in(&incoming, cutoff).await?
    } else {
        Vec::new()
    };
    let all: Vec<Uuid> = on_disk.iter().chain(&staged).copied().collect();
    let rows = sqlx::query!(
        "SELECT pid AS \"key!\", true AS \"named!\" FROM attachments WHERE pid = ANY($1) \
         UNION ALL SELECT storage_key, false FROM attachment_removals WHERE storage_key = ANY($1)",
        &all,
    )
    .fetch_all(pool)
    .await
    .map_err(std::io::Error::other)?;
    let known: std::collections::HashSet<Uuid> = rows.iter().map(|r| r.key).collect();
    let named: std::collections::HashSet<Uuid> =
        rows.iter().filter(|r| r.named).map(|r| r.key).collect();
    Ok(Orphans {
        named: on_disk.iter().filter(|k| named.contains(k)).count(),
        stored: on_disk.into_iter().filter(|k| !known.contains(k)).collect(),
        incoming: staged.into_iter().filter(|k| !known.contains(k)).collect(),
    })
}

/// Remove `orphans`: stored ones through the removal queue, so one the disk refuses is retried
/// hourly, and staged ones directly. Returns how many are still on disk.
///
/// # Errors
///
/// When the queue cannot be written.
pub async fn remove_orphans(
    pool: &sqlx::PgPool,
    dir: &Path,
    orphans: &Orphans,
) -> Result<usize, sqlx::Error> {
    sqlx::query!(
        "INSERT INTO attachment_removals (storage_key) SELECT unnest($1::uuid[]) \
         ON CONFLICT (storage_key) DO NOTHING",
        &orphans.stored,
    )
    .execute(pool)
    .await?;
    let mut left = remove_queued(pool, dir, &orphans.stored).await;
    for key in &orphans.incoming {
        let path = dir.join("incoming").join(key.to_string());
        match tokio::fs::remove_file(&path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::error!(%error, %key, "staged attachment file not removed");
                left = left.tally(1);
            }
        }
    }
    Ok(left)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_lives_in_a_directory_named_for_the_first_two_characters_of_its_key() {
        let key = Uuid::parse_str("ab34f1c2-0000-4000-8000-000000000001").unwrap();
        let path = place(Path::new("/files"), key);
        assert_eq!(
            path,
            Path::new("/files/ab/ab34f1c2-0000-4000-8000-000000000001")
        );
    }

    #[test]
    fn an_io_error_is_the_stores_io_error() {
        let error = StoreError::from(std::io::Error::other("disk full"));
        assert!(matches!(error, StoreError::Io(_)));
    }

    /// Exit 0 is clean, 1 is infected, any other answer or a program that will not start is a failure,
    /// and no command at all scans nothing.
    #[tokio::test]
    async fn the_scan_command_answers_clean_infected_or_failed() {
        let file = Path::new("/");
        assert!(matches!(scan("", file).await, Ok(())));
        assert!(matches!(scan("true", file).await, Ok(())));
        assert!(matches!(
            scan("false", file).await,
            Err(StoreError::Infected)
        ));
        let failed = scan("a-program-that-does-not-exist-9f3", file).await;
        assert!(
            matches!(failed, Err(StoreError::ScanFailed(why)) if why.contains("could not start"))
        );
        let other = scan("ls /a/path/that/does/not/exist/at/all", file).await;
        assert!(matches!(
            other,
            Err(StoreError::Infected | StoreError::ScanFailed(_))
        ));
    }

    #[tokio::test]
    async fn rotate_file_reseals_legacy_plaintext_rotates_keys_and_errors_on_missing() {
        use crate::crypto::{BYTES_MAGIC, Keyring};
        use base64::Engine as _;

        let dir = std::env::temp_dir().join(format!("crm-attach-rot-{}", Uuid::new_v4()));
        let key = Uuid::new_v4();
        let target = place(&dir, key);
        tokio::fs::create_dir_all(target.parent().unwrap())
            .await
            .unwrap();
        let plain = b"%PDF-1.7\nunit-rotation-payload\n%%EOF\n";
        tokio::fs::write(&target, plain).await.unwrap();

        let k1_spec = format!(
            "k1:{}",
            base64::engine::general_purpose::STANDARD.encode([0x31_u8; 32])
        );
        let k2_k1_spec = format!(
            "k2:{},{}",
            base64::engine::general_purpose::STANDARD.encode([0x32_u8; 32]),
            k1_spec
        );
        let k1 = Keyring::from_spec(&k1_spec).unwrap();
        let k2 = Keyring::from_spec(&k2_k1_spec).unwrap();

        // First rotation seals legacy plaintext under k1.
        assert!(rotate_file(&dir, key, &k1).await.unwrap());
        let on_disk = tokio::fs::read(&target).await.unwrap();
        assert!(on_disk.starts_with(BYTES_MAGIC));
        assert_eq!(k1.open_bytes(&on_disk).unwrap(), plain);

        // Re-running with k1 is a no-op.
        assert!(!rotate_file(&dir, key, &k1).await.unwrap());

        // Rotating to k2 re-seals under k2 and stays idempotent afterwards.
        assert!(rotate_file(&dir, key, &k2).await.unwrap());
        let on_disk_k2 = tokio::fs::read(&target).await.unwrap();
        assert_eq!(k2.open_bytes(&on_disk_k2).unwrap(), plain);
        assert!(!rotate_file(&dir, key, &k2).await.unwrap());

        // Missing attachment file returns an explicit error.
        assert!(rotate_file(&dir, Uuid::new_v4(), &k2).await.is_err());
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
}
