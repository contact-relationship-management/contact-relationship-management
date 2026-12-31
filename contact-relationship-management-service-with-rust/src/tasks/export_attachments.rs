//! `cargo run -- task export_attachments dir:<empty directory>`: every attached file, readable, for
//! the customer at the end of a contract (CRM-R109). Files are stored sealed with the field keys, so a
//! copy of the attachment volume is of no use once those keys are destroyed. Each file is opened,
//! checked against the size and SHA-256 its row records, and written as `<pid>.<extension>`, with
//! `manifest.json` and `SHA256SUMS` for the customer to check the delivery with.
//!
//! The manifest and the digests are written only when every file passed: their presence says the
//! export is complete.

use std::path::{Path, PathBuf};

use axa::prelude::*;
use axa::task::{TaskInfo, Vars};
use uuid::Uuid;

use crate::models::audit_logs::Model as Audit;
use crate::rules::digest::{hex, sha256};

/// One attachment as its row records it.
type Row = (Uuid, String, Uuid, String, String, i64, String);

/// The name a file is handed over under: its id, with the extension of the name it was given. The
/// given name itself is in the manifest and never names a path.
fn file_name(pid: Uuid, given: &str) -> String {
    match given.rsplit_once('.') {
        Some((_, extension))
            if !extension.is_empty() && extension.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            format!("{pid}.{}", extension.to_ascii_lowercase())
        }
        _ => pid.to_string(),
    }
}

/// Make `out`, readable by its owner alone, and refuse one that already holds anything.
async fn prepare(out: &Path) -> std::result::Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", out.display());
    tokio::fs::create_dir_all(out).await.map_err(failed)?;
    let mut entries = tokio::fs::read_dir(out).await.map_err(failed)?;
    if entries.next_entry().await.map_err(failed)?.is_some() {
        return Err(format!("{} is not empty", out.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(out, std::fs::Permissions::from_mode(0o700))
            .await
            .map_err(failed)?;
    }
    Ok(())
}

/// Create a new file holding `bytes`, readable by its owner alone.
async fn create(path: &Path, bytes: &[u8]) -> std::result::Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path).await.map_err(failed)?;
    tokio::io::AsyncWriteExt::write_all(&mut file, bytes)
        .await
        .map_err(failed)?;
    file.sync_all().await.map_err(failed)
}

/// Read one stored file and check it is the file that was uploaded.
async fn readable(dir: &Path, row: &Row) -> std::result::Result<Vec<u8>, String> {
    let (pid, _, _, _, _, size, digest) = row;
    let bytes = crate::attachments::get(dir, *pid)
        .await
        .map_err(|e| format!("attachment {pid}: {e}"))?;
    if i64::try_from(bytes.len()).ok() != Some(*size) || hex(&sha256(&[&bytes])) != *digest {
        return Err(format!(
            "attachment {pid}: the stored file is not the one that was uploaded"
        ));
    }
    Ok(bytes)
}

/// Write every attachment under `out`; returns how many, and the manifest's SHA-256.
///
/// # Errors
///
/// When `out` is not empty, a statement or a write fails, or any file cannot be read and checked
/// (every one is named). No manifest is written then.
async fn export(ctx: &AppContext, out: &Path) -> std::result::Result<(usize, String), String> {
    let pool = crate::db::pool(ctx);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT pid, subject_kind, subject_pid, name, content_type, size_bytes, sha256 \
         FROM attachments ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let settings = crate::settings::current();
    let dir = settings.attachment_dir.as_deref().map(PathBuf::from);
    prepare(out).await?;
    let mut manifest = Vec::new();
    let mut sums = Vec::new();
    let mut failed = Vec::new();
    for row in &rows {
        let dir = dir
            .as_deref()
            .ok_or("CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR is not set")?;
        let bytes = match readable(dir, row).await {
            Ok(bytes) => bytes,
            Err(why) => {
                failed.push(why);
                continue;
            }
        };
        let (pid, subject_kind, subject_pid, name, content_type, size_bytes, digest) = row;
        let file = file_name(*pid, name);
        create(&out.join(&file), &bytes).await?;
        sums.push(format!("{digest}  {file}\n"));
        manifest.push(serde_json::json!({
            "file": file,
            "pid": pid,
            "subject_kind": subject_kind,
            "subject_pid": subject_pid,
            "name": name,
            "content_type": content_type,
            "size_bytes": size_bytes,
            "sha256": digest,
        }));
    }
    if !failed.is_empty() {
        return Err(format!(
            "{} of {} attachments could not be exported, so there is no manifest; do not destroy the keys or the files:\n{}",
            failed.len(),
            rows.len(),
            failed.join("\n")
        ));
    }
    let count = manifest.len();
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    let manifest_sha256 = hex(&sha256(&[&manifest]));
    create(&out.join("manifest.json"), &manifest).await?;
    create(&out.join("SHA256SUMS"), sums.concat().as_bytes()).await?;
    let mut txn = pool.begin().await.map_err(|e| e.to_string())?;
    Audit::record_on(
        &mut txn,
        "deployment",
        Uuid::nil(),
        "attachments_exported",
        Some("task:export_attachments"),
        Some(serde_json::json!({ "count": count, "manifest_sha256": manifest_sha256 })),
    )
    .await
    .map_err(|e| e.to_string())?;
    txn.commit().await.map_err(|e| e.to_string())?;
    Ok((count, manifest_sha256))
}

/// The task, registered in `App::register_tasks`.
pub struct ExportAttachments;

#[async_trait]
impl Task for ExportAttachments {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "export_attachments".to_string(),
            detail: "write every attached file, decrypted and checked, to dir:<empty directory> (CRM-R109)"
                .to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, vars: &Vars) -> Result<()> {
        if let Some(other) = vars.cli.keys().find(|key| key.as_str() != "dir") {
            return Err(Error::string(&format!(
                "export_attachments takes only dir:<directory>, not `{other}`"
            )));
        }
        let out = vars
            .cli
            .get("dir")
            .filter(|dir| !dir.is_empty())
            .ok_or_else(|| Error::string("export_attachments needs dir:<empty directory>"))?;
        let (count, manifest_sha256) = export(ctx, Path::new(out))
            .await
            .map_err(|why| Error::string(&why))?;
        println!("{count} attachments written to {out}; manifest.json SHA-256 {manifest_sha256}");
        Ok(())
    }
}
