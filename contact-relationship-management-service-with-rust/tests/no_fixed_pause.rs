//! No test source waits for a fixed time (CRM-T347). A fixed pause is a guess about speed: it flakes on a loaded
//! machine and wastes time on a fast one. Wait on state with `wait::until`, or on a paused clock
//! (`#[tokio::test(start_paused = true)]`, where `sleep` advances virtual time and costs nothing).

use std::path::Path;

fn sources(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn no_test_source_sleeps_for_a_fixed_time() {
    let mut found = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests"),
        &mut found,
    );
    assert!(found.len() > 10, "the census found the test sources");
    let mut offenders = Vec::new();
    for path in found {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // This file names the call to forbid it; `wait.rs` is the one helper; a paused clock is virtual time.
        if name == "no_fixed_pause.rs" || name == "wait.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        if text.contains("sleep(") && !text.contains("start_paused = true") {
            offenders.push(path.display().to_string());
        }
    }
    assert!(offenders.is_empty(), "fixed pauses in: {offenders:?}");
}
