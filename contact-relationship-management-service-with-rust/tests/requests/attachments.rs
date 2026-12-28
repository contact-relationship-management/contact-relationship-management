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
