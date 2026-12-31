//! `task export_attachments` (CRM-R109, CRM-T582): at the end of a contract the customer receives
//! files they can open, each checked against the digest taken when it was uploaded.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use axa_test::prelude::*;
use axum::body::Bytes;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use contact_relationship_management::app::App;
use contact_relationship_management::crypto::{self, Keyring};
use serde_json::Value;
use serial_test::serial;

use super::seed_contact;
use crate::scoped_auth::scoped;

const PDF: &[u8] = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n";

/// A directory for one test, removed when the test ends.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("crm-export-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The process keyring, taken away again when the test ends.
struct Keys;

impl Drop for Keys {
    fn drop(&mut self) {
        crypto::install(None);
    }
}

fn export(store: &Path, out: &Path, keys: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_contact-relationship-management"));
    command
        .args(["task", "export_attachments"])
        .arg(format!("dir:{}", out.display()))
        .env("APP_ENV", "development")
        .env("CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR", store)
        .env_remove("CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS")
        .env_remove("CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS_FILE");
    if let Some(keys) = keys {
        command.env("CONTACT_RELATIONSHIP_MANAGEMENT_FIELD_KEYS", keys);
    }
    command.output().expect("the binary runs")
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[tokio::test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
async fn the_exit_export_hands_over_readable_files_and_refuses_one_it_cannot_check() {
    let store = Dir::new();
    let path = store.0.to_string_lossy().to_string();
    let _scope = scoped(|s| {
        s.attachment_dir = Some(path);
        s.attachment_max_bytes = 1000;
    });
    let spec = format!("exit1:{}", STANDARD.encode([7_u8; 32]));
    let _keys = Keys;
    request::<App, _, _>(|request, _ctx| async move {
        crypto::install(Some(Keyring::from_spec(&spec).unwrap()));
        let contact = seed_contact!(&request, "Leaving Customer").await;
        let made = request
            .post(&format!(
                "/api/contacts/{contact}/attachments?name=contract.pdf"
            ))
            .content_type("application/octet-stream")
            .bytes(Bytes::from(PDF.to_vec()))
            .await;
        made.assert_status_ok();
        let made: Value = made.json();
        let pid = made["pid"].as_str().unwrap().to_string();
        let stored = store.0.join(&pid[..2]).join(&pid);
        assert_ne!(std::fs::read(&stored).unwrap(), PDF, "sealed at rest");

        let out = Dir::new();
        let done = export(&store.0, &out.0, Some(&spec));
        assert!(done.status.success(), "{}", said(&done));
        let file = format!("{pid}.pdf");
        assert_eq!(std::fs::read(out.0.join(&file)).unwrap(), PDF);
        let digest = made["sha256"].as_str().unwrap();
        assert_eq!(
            std::fs::read_to_string(out.0.join("SHA256SUMS")).unwrap(),
            format!("{digest}  {file}\n")
        );
        let manifest: Value =
            serde_json::from_slice(&std::fs::read(out.0.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest[0]["file"], file.as_str());
        assert_eq!(manifest[0]["name"], "contract.pdf");
        assert_eq!(manifest[0]["subject_pid"], contact.to_string().as_str());
        let trail: Value = request
            .get(&format!("/api/audits/{}", uuid::Uuid::nil()))
            .await
            .json();
        assert!(
            trail
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["action"] == "attachments_exported"),
            "{trail}"
        );

        // A directory that holds something already could pass off old files as this export.
        let again = export(&store.0, &out.0, Some(&spec));
        assert!(!again.status.success(), "{}", said(&again));

        // Without the keys, or with a file changed or gone, nothing says the export is complete.
        let refused = |keys: Option<&str>, why: &str| {
            let out = Dir::new();
            let done = export(&store.0, &out.0, keys);
            assert!(!done.status.success(), "{why}: {}", said(&done));
            assert!(said(&done).contains(&pid), "{why}: {}", said(&done));
            assert!(!out.0.join("SHA256SUMS").exists(), "{why}");
            assert!(!out.0.join("manifest.json").exists(), "{why}");
        };
        refused(None, "no keys");
        std::fs::write(&stored, b"%PDF-changed").unwrap();
        refused(Some(&spec), "a changed file");
        std::fs::remove_file(&stored).unwrap();
        refused(Some(&spec), "a missing file");
    })
    .await;
}
