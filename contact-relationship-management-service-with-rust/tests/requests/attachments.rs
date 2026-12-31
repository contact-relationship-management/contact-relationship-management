//! File attachments (CRM-R42): the allow-list, the scan hook, downloads that are always
//! attachments, the integrity check, subject access and erasure.

use sqlx::Row as _;
use std::path::{Path, PathBuf};

use axa_test::prelude::*;
use axum::body::Bytes;
use contact_relationship_management::app::App;
use serde_json::{Value, json};
use serial_test::serial;

use super::seed_contact;
use crate::scoped_auth::scoped;

/// A fresh directory for one test's files, removed when the test ends.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("crm-attach-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn files(&self) -> usize {
        fn walk(p: &Path) -> usize {
            std::fs::read_dir(p)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|e| {
                            if e.path().is_dir() {
                                walk(&e.path())
                            } else {
                                1
                            }
                        })
                        .sum()
                })
                .unwrap_or(0)
        }
        walk(&self.0)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const PDF: &[u8] = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n";

macro_rules! upload {
    ($request:expr, $contact:expr, $name:expr, $body:expr) => {
        $request
            .post(&format!(
                "/api/contacts/{}/attachments?name={}",
                $contact, $name
            ))
            .content_type("application/octet-stream")
            .bytes(Bytes::from($body))
            .await
    };
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_file_is_stored_listed_downloaded_and_deleted() {
    let dir = Dir::new();
    let path = dir.0.to_string_lossy().to_string();
    let _scope = scoped(|s| {
        s.attachment_dir = Some(path);
        s.attachment_max_bytes = 1000;
    });
    request::<App, _, _>(|request, _ctx| async move {
        let contact = seed_contact!(&request, "File Holder").await;
        let made = upload!(&request, contact, "..%2F..%2Fcontract.pdf", PDF.to_vec());
        made.assert_status_ok();
        let made: Value = made.json();
        assert_eq!(made["name"], "contract.pdf", "the path is dropped");
        assert_eq!(made["content_type"], "application/pdf");
        assert_eq!(made["size_bytes"], PDF.len());
        let pid = made["pid"].as_str().unwrap().to_string();
        assert_eq!(dir.files(), 1);

        let listed: Vec<Value> = request
            .get(&format!("/api/contacts/{contact}/attachments"))
            .await
            .json();
        assert_eq!(listed.len(), 1);

        let download = request
            .get(&format!("/api/attachments/{pid}/content"))
            .await;
        download.assert_status_ok();
        assert_eq!(download.as_bytes().as_ref(), PDF);
        // A download is a disclosure: it is in the file's trail (CRM-R104).
        let trail: Value = request.get(&format!("/api/audits/{pid}")).await.json();
        assert!(
            trail
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["action"] == "downloaded" && row["entity"] == "attachment"),
            "{trail}"
        );
        let headers = download.headers();
        assert!(
            headers["content-disposition"]
                .to_str()
                .unwrap()
                .starts_with("attachment; filename=\"contract.pdf\"")
        );
        assert_eq!(headers["x-content-type-options"], "nosniff");
        assert_eq!(headers["content-type"], "application/pdf");

        // Refusals: a type off the list, a file that is not what its name says, an empty file,
        // one over the limit, an unknown record.
        for (name, body) in [
            ("run.exe", b"MZ".to_vec()),
            ("page.html", b"<script>alert(1)</script>".to_vec()),
            ("fake.pdf", b"<script>alert(1)</script>".to_vec()),
            ("empty.txt", Vec::new()),
            ("big.txt", vec![b'x'; 1001]),
        ] {
            let r = upload!(&request, contact, name, body);
            r.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        }
        upload!(&request, uuid::Uuid::new_v4(), "a.txt", b"hi".to_vec())
            .assert_status(axum::http::StatusCode::NOT_FOUND);
        assert_eq!(dir.files(), 1, "nothing refused was kept");

        // A file changed on disk is not served.
        let stored = walkdir_first(&dir.0);
        std::fs::write(&stored, b"%PDF-tampered").unwrap();
        request
            .get(&format!("/api/attachments/{pid}/content"))
            .await
            .assert_status(axum::http::StatusCode::SERVICE_UNAVAILABLE);

        // Deleting removes the row and the file.
        request
            .delete(&format!("/api/attachments/{pid}"))
            .await
            .assert_status_ok();
        assert_eq!(dir.files(), 0);
        request
            .get(&format!("/api/attachments/{pid}/content"))
            .await
            .assert_status(axum::http::StatusCode::NOT_FOUND);
    })
    .await;
}

fn walkdir_first(root: &Path) -> PathBuf {
    for entry in std::fs::read_dir(root).unwrap().flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = std::fs::read_dir(&p)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .find(|q| q.is_file())
            {
                return found;
            }
            let inner = walkdir_first(&p);
            if inner.is_file() {
                return inner;
            }
        }
    }
    root.to_path_buf()
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn attachments_are_off_until_a_directory_is_configured() {
    let _scope = scoped(|s| s.attachment_dir = None);
    request::<App, _, _>(|request, _ctx| async move {
        let contact = seed_contact!(&request, "No Disk").await;
        upload!(&request, contact, "a.txt", b"hi".to_vec())
            .assert_status(axum::http::StatusCode::SERVICE_UNAVAILABLE);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_scan_hook_refuses_the_infected_and_the_unscannable() {
    let dir = Dir::new();
    let path = dir.0.to_string_lossy().to_string();
    let script = dir.0.join("scan.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\ncase \"$(cat \"$1\")\" in\n  *EICAR*) exit 1 ;;\n  *BREAK*) exit 2 ;;\nesac\nexit 0\n",
    )
    .unwrap();
    let command = format!("sh {}", script.display());
    let _scope = scoped(|s| {
        s.attachment_dir = Some(path);
        s.attachment_scan_command = Some(command);
    });
    request::<App, _, _>(|request, ctx| async move {
        let contact = seed_contact!(&request, "Scanned").await;
        let before = dir.files();
        upload!(&request, contact, "clean.txt", b"just words".to_vec()).assert_status_ok();
        assert_eq!(dir.files(), before + 1);
        let infected = upload!(&request, contact, "bad.txt", b"X5O EICAR test".to_vec());
        infected.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        let broken = upload!(&request, contact, "odd.txt", b"BREAK the scanner".to_vec());
        broken.assert_status(axum::http::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(dir.files(), before + 1, "neither refused file was kept");
        let held = sqlx::query(sqlx::AssertSqlSafe(
            "SELECT count(*) AS n FROM attachments".to_string(),
        ))
        .fetch_optional(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap()
        .unwrap()
        .try_get::<i64, _>("n")
        .unwrap();
        assert_eq!(held, 1);
        let audited = sqlx::query(sqlx::AssertSqlSafe(
            "SELECT count(*) AS n FROM audit_logs WHERE entity = 'attachment' \
                 AND action = 'refused_infected'"
                .to_string(),
        ))
        .fetch_optional(contact_relationship_management::db::pool(&ctx))
        .await
        .unwrap()
        .unwrap()
        .try_get::<i64, _>("n")
        .unwrap();
        assert_eq!(audited, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn subject_access_lists_the_files_and_erasure_deletes_them() {
    let dir = Dir::new();
    let path = dir.0.to_string_lossy().to_string();
    let _scope = scoped(|s| s.attachment_dir = Some(path));
    request::<App, _, _>(|request, _ctx| async move {
        let contact = seed_contact!(&request, "Erase My Files").await;
        upload!(&request, contact, "a.txt", b"first".to_vec()).assert_status_ok();
        upload!(&request, contact, "b.pdf", PDF.to_vec()).assert_status_ok();
        assert_eq!(dir.files(), 2);
        let export: Value = request
            .get(&format!("/api/contacts/{contact}/subject-access"))
            .await
            .json();
        let names: Vec<&str> = export["attachments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["a.txt", "b.pdf"]);
        request
            .post(&format!("/api/contacts/{contact}/erase"))
            .await
            .assert_status_ok();
        assert_eq!(dir.files(), 0, "the files are gone from disk");
        let _ = json!(null);
    })
    .await;
}

async fn queued(pool: &sqlx::PgPool) -> i64 {
    sqlx::query(sqlx::AssertSqlSafe(
        "SELECT count(*) AS n FROM attachment_removals".to_string(),
    ))
    .fetch_one(pool)
    .await
    .unwrap()
    .try_get::<i64, _>("n")
    .unwrap()
}

/// CRM-T325: with the volume away at the time of an erasure, the removal is remembered and done
/// when it is back; an absent volume never counts as an absent file.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_file_that_could_not_be_removed_is_retried_until_it_is_gone() {
    let dir = Dir::new();
    let path = dir.0.to_string_lossy().to_string();
    let _scope = scoped(|s| s.attachment_dir = Some(path));
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let contact = seed_contact!(&request, "Away Volume").await;
        upload!(&request, contact, "a.txt", b"first".to_vec()).assert_status_ok();
        let away = Dir(dir.0.with_extension("away"));
        std::fs::rename(&dir.0, &away.0).unwrap();

        let erased: Value = request
            .post(&format!("/api/contacts/{contact}/erase"))
            .await
            .json();
        assert_eq!(erased["files_not_removed"], 1, "{erased}");
        assert_eq!(queued(pool).await, 1);
        let retry = contact_relationship_management::attachments::retry_removals;
        assert_eq!(retry(pool, &dir.0).await.unwrap(), 1, "still away");

        std::fs::rename(&away.0, &dir.0).unwrap();
        assert_eq!(dir.files(), 1);
        assert_eq!(retry(pool, &dir.0).await.unwrap(), 0);
        assert_eq!(dir.files(), 0);
        assert_eq!(queued(pool).await, 0);
    })
    .await;
}

/// A file uploaded to a contact while the contact is being erased waits for the erasure and is
/// refused: no row is kept and the stored file is removed (CRM-T409).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn a_file_uploaded_during_an_erasure_is_not_kept() {
    let dir = Dir::new();
    let path = dir.0.to_string_lossy().to_string();
    let _scope = scoped(|s| {
        s.attachment_dir = Some(path);
        s.attachment_max_bytes = 1000;
    });
    request::<App, _, _>(|request, ctx| async move {
        let contact = seed_contact!(&request, "Erased Meanwhile").await;
        // The erasure runs on a second connection (the app's test pool has one) and commits a
        // little later.
        let uri = std::env::var("DB_URL").unwrap_or_else(|_| ctx.config.database.uri.clone());
        let other = sqlx::PgPool::connect(&uri).await.unwrap();
        let mut erasure = other.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM contacts WHERE pid = $1::uuid FOR UPDATE")
            .bind(&contact)
            .execute(&mut *erasure)
            .await
            .unwrap();
        sqlx::query("UPDATE contacts SET deleted_at = now() WHERE pid = $1::uuid")
            .bind(&contact)
            .execute(&mut *erasure)
            .await
            .unwrap();
        let upload = async { upload!(&request, contact, "record.pdf", PDF.to_vec()).status_code() };
        let commit = super::commit_once_blocked(&other, erasure);
        let (status, ()) = tokio::join!(upload, commit);
        assert_eq!(status, 404, "the file was kept after the erasure");
        let rows = sqlx::query("SELECT 1 FROM attachments WHERE subject_pid = $1::uuid")
            .bind(&contact)
            .fetch_all(&other)
            .await
            .unwrap();
        assert!(
            rows.is_empty(),
            "an attachment row was kept on the erased contact"
        );
        assert_eq!(dir.files(), 0, "the stored file was removed");
    })
    .await;
}

/// CRM-T325: a file left by an upload that never committed its row, and one left in `incoming/`,
/// are found and removed; a file a row names, one queued for removal, a file younger than the age
/// asked for, and a name that is not a key are left alone.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn files_nothing_names_are_found_and_removed() {
    use contact_relationship_management::attachments::{find_orphans, remove_orphans};
    use std::time::Duration;
    let dir = Dir::new();
    let path = dir.0.to_string_lossy().to_string();
    let _scope = scoped(|s| s.attachment_dir = Some(path));
    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let contact = seed_contact!(&request, "Kept File").await;
        upload!(&request, contact, "kept.txt", b"kept".to_vec()).assert_status_ok();
        let write = |rel: String| {
            let file = dir.0.join(rel);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"left").unwrap();
        };
        let key = |n: u8| format!("ab34f1c2-0000-4000-8000-00000000000{n}");
        write(format!("ab/{}", key(1)));
        write(format!("ab/{}", key(2)));
        write(format!("incoming/{}", key(3)));
        write("ab/not-a-key".to_string());
        sqlx::query("INSERT INTO attachment_removals (storage_key) VALUES ($1::uuid)")
            .bind(key(2))
            .execute(pool)
            .await
            .unwrap();

        let young = find_orphans(pool, &dir.0, Duration::from_hours(1))
            .await
            .unwrap();
        assert!(
            young.stored.is_empty() && young.incoming.is_empty(),
            "{young:?}"
        );
        let found = find_orphans(pool, &dir.0, Duration::ZERO).await.unwrap();
        assert_eq!(
            found
                .stored
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            [key(1)]
        );
        assert_eq!(
            found
                .incoming
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            [key(3)]
        );
        assert_eq!(found.named, 1, "the uploaded file");

        assert_eq!(remove_orphans(pool, &dir.0, &found).await.unwrap(), 0);
        assert!(!dir.0.join(format!("ab/{}", key(1))).exists());
        assert!(!dir.0.join(format!("incoming/{}", key(3))).exists());
        assert!(
            dir.0.join(format!("ab/{}", key(2))).exists(),
            "the queued one is the retry's"
        );
        assert!(dir.0.join("ab/not-a-key").exists());
        let again = find_orphans(pool, &dir.0, Duration::ZERO).await.unwrap();
        assert!(
            again.stored.is_empty() && again.incoming.is_empty(),
            "{again:?}"
        );
        assert_eq!(again.named, 1, "the uploaded file is still there");
        assert_eq!(
            queued(pool).await,
            1,
            "only the queued one, cleared by its own retry"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn keyed_upload_and_escaped_import_reach_their_domain_limits() {
    const SIZE: usize = 10 * 1024 * 1024;
    let dir = Dir::new();
    let _scope = scoped(|s| {
        s.attachment_dir = Some(dir.0.to_string_lossy().to_string());
        s.attachment_max_bytes = 10_485_760;
    });
    request::<App, _, _>(|request, _ctx| async move {
        let contact = seed_contact!(&request, "Limit").await;
        for n in [SIZE, SIZE, SIZE + 1] {
            let reply = request
                .post(&format!(
                    "/api/contacts/{contact}/attachments?name=large.txt"
                ))
                .add_header("idempotency-key", format!("file-{n}"))
                .content_type("application/octet-stream")
                .bytes(Bytes::from(vec![b'x'; n]))
                .await;
            if n == SIZE {
                reply.assert_status_ok();
            } else {
                reply.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
            }
        }
        assert_eq!(dir.files(), 1);
        // The ordinary router limit must also allow a full upload without a replay key.
        request
            .post(&format!(
                "/api/contacts/{contact}/attachments?name=ordinary.txt"
            ))
            .content_type("application/octet-stream")
            .bytes(Bytes::from(vec![b'y'; SIZE]))
            .await
            .assert_status_ok();
        assert_eq!(dir.files(), 2);
        for kind in ["lead", "contact", "account"] {
            for n in [1_000_000, 1_000_001] {
                let csv = format!("Name\n{}", "\u{1}".repeat(n - 5));
                let reply = request
                    .post(&format!("/api/{kind}-imports/preview"))
                    .add_header("idempotency-key", format!("{kind}-{n}"))
                    .json(&json!({"csv": csv}))
                    .await;
                if n == 1_000_000 {
                    reply.assert_status_ok();
                } else {
                    reply.assert_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY);
                }
            }
        }
        request
            .post("/api/contacts")
            .add_header("idempotency-key", "ordinary")
            .json(&json!({"display_name": "x".repeat(1_048_576)}))
            .await
            .assert_status(axum::http::StatusCode::PAYLOAD_TOO_LARGE);
    })
    .await;
}

/// CRM-T279 / CRM-R102: attachments are sealed on disk with AES-256-GCM when a field-encryption
/// keyring is active, decrypt cleanly on download, reject tampering or missing keys, and re-seal
/// on `rotate_field_keys` (including legacy plaintext files written before encryption was enabled).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn attachments_are_sealed_at_rest_and_rotated_with_field_keys() {
    use base64::Engine as _;
    use contact_relationship_management::crypto::{BYTES_MAGIC, Keyring, current, install};

    let k1_spec = format!(
        "k1:{}",
        base64::engine::general_purpose::STANDARD.encode([0x11_u8; 32])
    );
    let k2_k1_spec = format!(
        "k2:{},{}",
        base64::engine::general_purpose::STANDARD.encode([0x22_u8; 32]),
        k1_spec
    );
    let k2_only_spec = format!(
        "k2:{}",
        base64::engine::general_purpose::STANDARD.encode([0x22_u8; 32])
    );

    let dir = Dir::new();
    let dir_str = dir.0.to_string_lossy().to_string();
    let _scope = scoped(|s| {
        s.attachment_dir = Some(dir_str);
        s.attachment_max_bytes = 10_000;
    });
    let prev_ring = current();

    // Ensure keyring is restored even on panic.
    struct Restore(Option<std::sync::Arc<Keyring>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            install(self.0.as_ref().map(|arc| (**arc).clone()));
        }
    }
    let _restore = Restore(prev_ring);

    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let contact = seed_contact!(&request, "Encrypted File Holder").await;

        // 1. Legacy plaintext upload before encryption is enabled.
        install(None);
        let legacy_body = b"%PDF-1.7\nlegacy-unsealed-marker-991\n%%EOF\n";
        let legacy_resp = upload!(&request, contact, "legacy.pdf", legacy_body.to_vec());
        legacy_resp.assert_status_ok();
        let legacy_pid = legacy_resp.json::<Value>()["pid"]
            .as_str()
            .unwrap()
            .to_string();
        let legacy_path = dir.0.join(&legacy_pid[..2]).join(&legacy_pid);
        assert_eq!(std::fs::read(&legacy_path).unwrap(), legacy_body);

        // 2. Enable key k1 and upload a new file: bytes on disk must be ciphertext, not plaintext.
        install(Some(Keyring::from_spec(&k1_spec).unwrap()));
        let secret_body = b"%PDF-1.7\nsecret-sealed-marker-442\n%%EOF\n";
        let sealed_resp = upload!(&request, contact, "secret.pdf", secret_body.to_vec());
        sealed_resp.assert_status_ok();
        let sealed_pid = sealed_resp.json::<Value>()["pid"]
            .as_str()
            .unwrap()
            .to_string();
        let sealed_path = dir.0.join(&sealed_pid[..2]).join(&sealed_pid);
        let raw_on_disk = std::fs::read(&sealed_path).unwrap();
        assert!(raw_on_disk.starts_with(BYTES_MAGIC));
        assert!(
            !raw_on_disk
                .windows(b"secret-sealed-marker-442".len())
                .any(|w| w == b"secret-sealed-marker-442"),
            "plaintext leaked to disk"
        );

        // Both the legacy file and the sealed file download cleanly with original bytes.
        let dl_legacy = request
            .get(&format!("/api/attachments/{legacy_pid}/content"))
            .await;
        dl_legacy.assert_status_ok();
        assert_eq!(dl_legacy.as_bytes().as_ref(), legacy_body);

        let dl_sealed = request
            .get(&format!("/api/attachments/{sealed_pid}/content"))
            .await;
        dl_sealed.assert_status_ok();
        assert_eq!(dl_sealed.as_bytes().as_ref(), secret_body);

        // Without any keyring configured, the sealed attachment fails closed (503).
        install(None);
        request
            .get(&format!("/api/attachments/{sealed_pid}/content"))
            .await
            .assert_status(axum::http::StatusCode::SERVICE_UNAVAILABLE);

        // 3. Rotate to k2 (keeping k1 for decryption): both legacy and k1 files are re-sealed under k2.
        install(Some(Keyring::from_spec(&k2_k1_spec).unwrap()));
        let report = contact_relationship_management::tasks::rotate_field_keys::rotate(pool)
            .await
            .unwrap();
        let file_count = report
            .iter()
            .find(|(col, _)| col == "attachments (files)")
            .map(|(_, n)| *n)
            .unwrap_or(0);
        assert!(file_count >= 2, "expected both files rotated: {report:?}");

        // After retiring k1, both files still decrypt under k2 alone, and legacy is now ciphertext on disk.
        install(Some(Keyring::from_spec(&k2_only_spec).unwrap()));
        let legacy_after = std::fs::read(&legacy_path).unwrap();
        assert!(legacy_after.starts_with(BYTES_MAGIC));
        assert!(
            !legacy_after
                .windows(b"legacy-unsealed-marker-991".len())
                .any(|w| w == b"legacy-unsealed-marker-991")
        );
        let dl_legacy2 = request
            .get(&format!("/api/attachments/{legacy_pid}/content"))
            .await;
        dl_legacy2.assert_status_ok();
        assert_eq!(dl_legacy2.as_bytes().as_ref(), legacy_body);
        let dl_sealed2 = request
            .get(&format!("/api/attachments/{sealed_pid}/content"))
            .await;
        dl_sealed2.assert_status_ok();
        assert_eq!(dl_sealed2.as_bytes().as_ref(), secret_body);

        // Second rotation is idempotent (0 files rewritten).
        let report2 = contact_relationship_management::tasks::rotate_field_keys::rotate(pool)
            .await
            .unwrap();
        let file_count2 = report2
            .iter()
            .find(|(col, _)| col == "attachments (files)")
            .map(|(_, n)| *n)
            .unwrap_or(99);
        assert_eq!(file_count2, 0, "{report2:?}");
    })
    .await;
}

/// Key rotation goes on past a file it cannot read, then fails naming it; and with attachments
/// stored but no directory set it fails rather than saying nothing (CRM-R102).
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn rotation_reports_every_file_it_could_not_re_seal() {
    use contact_relationship_management::crypto::{BYTES_MAGIC, current, install};
    use contact_relationship_management::tasks::rotate_field_keys::rotate;

    let dir = Dir::new();
    let dir_str = dir.0.to_string_lossy().to_string();
    let _scope = scoped(|s| s.attachment_dir = Some(dir_str));
    let _restore = RestoreRing(current());

    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx);
        let contact = seed_contact!(&request, "Missing File").await;
        install(None);
        let mut pids = Vec::new();
        for name in ["first.pdf", "second.pdf"] {
            let made = upload!(&request, contact, name, PDF.to_vec());
            made.assert_status_ok();
            pids.push(made.json::<Value>()["pid"].as_str().unwrap().to_string());
        }
        let path = |pid: &str| dir.0.join(&pid[..2]).join(pid);
        std::fs::remove_file(path(&pids[0])).unwrap();

        install(Some(ring(&[("k1", 0x41)])));
        let why = rotate(pool).await.unwrap_err();
        assert!(why.contains(&pids[0]), "{why}");
        assert!(
            std::fs::read(path(&pids[1]))
                .unwrap()
                .starts_with(BYTES_MAGIC),
            "the file after the missing one is re-sealed"
        );

        let _unset = scoped(|s| s.attachment_dir = None);
        let why = rotate(pool).await.unwrap_err();
        assert!(
            why.contains("CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR"),
            "{why}"
        );
    })
    .await;
}

/// A file being deleted while keys are rotated is not written back: rotation takes the
/// attachment's row before it rewrites the file, so it waits for the deletion and then skips it.
#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL)"]
async fn rotation_does_not_write_back_a_file_being_deleted() {
    use contact_relationship_management::crypto::{current, install};
    use contact_relationship_management::tasks::rotate_field_keys::rotate;

    let dir = Dir::new();
    let dir_str = dir.0.to_string_lossy().to_string();
    let _scope = scoped(|s| s.attachment_dir = Some(dir_str));
    let _restore = RestoreRing(current());

    request::<App, _, _>(|request, ctx| async move {
        let pool = contact_relationship_management::db::pool(&ctx).clone();
        let contact = seed_contact!(&request, "Deleted Meanwhile").await;
        install(None);
        let made = upload!(&request, contact, "gone.pdf", PDF.to_vec());
        made.assert_status_ok();
        let pid = made.json::<Value>()["pid"].as_str().unwrap().to_string();
        let path = dir.0.join(&pid[..2]).join(&pid);
        install(Some(ring(&[("k1", 0x42)])));

        // The harness's pool holds one connection, which rotation uses here; the deletion and
        // the observer need their own.
        let extra = sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .connect_with((*pool.connect_options()).clone())
            .await
            .unwrap();
        let mut deleting = extra.begin().await.unwrap();
        sqlx::query("DELETE FROM attachments WHERE pid = $1::uuid")
            .bind(&pid)
            .execute(&mut *deleting)
            .await
            .unwrap();
        let other = pool.clone();
        let rotating = tokio::spawn(async move { rotate(&other).await });
        crate::wait::until("rotation waits for the deletion", || async {
            assert!(!rotating.is_finished(), "rotation did not wait");
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname = current_database() \
                 AND wait_event_type = 'Lock' AND query LIKE '%FROM attachments%FOR UPDATE%')",
            )
            .fetch_one(&extra)
            .await
            .unwrap()
        })
        .await;
        deleting.commit().await.unwrap();
        std::fs::remove_file(&path).unwrap();
        rotating.await.unwrap().unwrap();
        assert!(!path.exists(), "the deleted file was written back");
    })
    .await;
}

/// The process keyring as a test found it, put back when it ends.
struct RestoreRing(Option<std::sync::Arc<contact_relationship_management::crypto::Keyring>>);

impl Drop for RestoreRing {
    fn drop(&mut self) {
        contact_relationship_management::crypto::install(
            self.0.as_ref().map(|ring| (**ring).clone()),
        );
    }
}

/// A keyring of `(id, key byte)`, newest first.
fn ring(keys: &[(&str, u8)]) -> contact_relationship_management::crypto::Keyring {
    use base64::Engine as _;
    let spec: Vec<String> = keys
        .iter()
        .map(|(id, byte)| {
            format!(
                "{id}:{}",
                base64::engine::general_purpose::STANDARD.encode([*byte; 32])
            )
        })
        .collect();
    contact_relationship_management::crypto::Keyring::from_spec(&spec.join(",")).unwrap()
}
