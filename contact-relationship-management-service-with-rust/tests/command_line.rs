//! What the real binary says about itself, and what it refuses before it connects (CRM-T200,
//! CRM-T201).

// They start the binary, which reads the environment, so they wait for any test that sets it
// (CRM-T263).
use serial_test::serial;

use std::process::{Command, Output};

fn run(args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_contact-relationship-management"));
    command
        .args(args)
        .env_remove("DB_ALLOW_INSECURE")
        .env_remove("AXA_DESTROY_DATA");
    for (name, value) in env {
        command.env(name, value);
    }
    command.output().expect("the binary runs")
}

#[test]
#[serial]
fn check_rejects_bad_modes_independently_without_revealing_values() {
    for mode in ["MAIL_MODE", "EVENT_TRANSPORT"] {
        let key = format!("CONTACT_RELATIONSHIP_MANAGEMENT_{mode}");
        let result = Command::new(env!("CARGO_BIN_EXE_contact-relationship-management"))
            .env_clear()
            .env("APP_ENV", "development")
            .env(&key, "private-value")
            .arg("check")
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!result.status.success() && text.contains(&key), "{text}");
        assert!(!text.contains("private-value"));
        if mode == "MAIL_MODE" {
            for name in [
                "simulated",
                "smtp",
                "brevo",
                "mailjet",
                "ses",
                "azure",
                "mailgun",
                "sendgrid",
            ] {
                assert!(text.contains(name), "{text}");
            }
        }
    }
}

#[test]
#[serial]
fn version_names_this_service_and_not_axa() {
    let text = String::from_utf8(run(&["--version"], &[]).stdout).unwrap();
    assert!(text.starts_with(env!("CARGO_PKG_NAME")), "{text}");
    assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
}

#[test]
#[serial]
fn help_describes_this_service() {
    let text = String::from_utf8(run(&["--help"], &[]).stdout).unwrap();
    assert!(text.contains(env!("CARGO_PKG_DESCRIPTION")), "{text}");
}

#[test]
#[serial]
fn production_refuses_a_database_address_that_could_go_in_the_clear() {
    let production = [
        ("APP_ENV", "production"),
        ("DB_URL", "postgres://crm:crm@db.example.com:5432/crm"),
        (
            "CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL",
            "redis://redis.example.com:6379",
        ),
    ];
    let refused = run(&["check"], &production);
    let text = String::from_utf8_lossy(&refused.stderr);
    assert!(!refused.status.success());
    assert!(text.contains("sslmode"), "{text}");
    assert!(
        !text.contains("crm:crm"),
        "the password must not be printed: {text}"
    );
}

/// The same for Redis (CRM-T279), from `check` and from a start, which gets no further: the database
/// here does not exist. The password is not printed.
#[test]
#[serial]
fn production_refuses_a_redis_address_that_could_go_in_the_clear() {
    const ALLOW: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_ALLOW_INSECURE";
    let with = |redis: &'static str, allow: &'static str| {
        [
            ("APP_ENV", "production"),
            (
                "DB_URL",
                "postgres://crm:crm@db.invalid:5432/crm?sslmode=require",
            ),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL", redis),
            (ALLOW, allow),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH", "1"),
            ("CONTACT_RELATIONSHIP_MANAGEMENT_DEPLOYMENT_ID", "acme-prod"),
            (
                "CONTACT_RELATIONSHIP_MANAGEMENT_CURSOR_SECRET",
                "a-cursor-secret-of-thirty-two-bytes!",
            ),
        ]
    };
    let clear = "redis://:hunter2@redis.example.com:6379";
    for command in ["check", "start"] {
        let refused = run(&[command], &with(clear, "false"));
        let text = String::from_utf8_lossy(&refused.stderr);
        assert!(!refused.status.success(), "{command}");
        assert!(text.contains(ALLOW), "{command}: {text}");
        assert!(!text.contains("hunter2"), "{command}: {text}");
    }
    for fine in [
        with(clear, "true"),
        with("rediss://redis.example.com:6379", "false"),
    ] {
        let checked = run(&["check"], &fine);
        let text = String::from_utf8_lossy(&checked.stderr);
        assert!(checked.status.success(), "{text}");
    }
}

/// No database is reachable here, so a refusal that names the setting can only come from the
/// check that runs before the service connects.
#[test]
#[serial]
fn commands_that_destroy_data_are_refused_before_connecting() {
    let unreachable = "postgres://crm:crm@127.0.0.1:1/crm";
    for command in [
        ["db", "down", "1"].as_slice(),
        ["db", "reset"].as_slice(),
        ["db", "truncate"].as_slice(),
    ] {
        for env in [
            [("APP_ENV", "development"), ("DB_URL", unreachable)].as_slice(),
            [
                ("APP_ENV", "production"),
                ("AXA_DESTROY_DATA", "true"),
                ("DB_URL", unreachable),
            ]
            .as_slice(),
        ] {
            let refused = run(command, env);
            let text = String::from_utf8_lossy(&refused.stderr);
            assert!(!refused.status.success(), "{command:?} {env:?}");
            assert!(
                text.contains("AXA_DESTROY_DATA"),
                "{command:?} {env:?}: {text}"
            );
        }
    }
}

/// The setting opens the guard outside production: this call gets as far as the database.
#[test]
#[serial]
fn the_setting_lets_a_destructive_command_through_in_development() {
    let attempted = run(
        &["db", "down", "1"],
        &[
            ("APP_ENV", "development"),
            ("AXA_DESTROY_DATA", "true"),
            ("DB_URL", "postgres://crm:crm@127.0.0.1:1/crm"),
            ("DB_CONNECT_TIMEOUT", "100"),
        ],
    );
    let text = String::from_utf8_lossy(&attempted.stderr);
    assert!(!attempted.status.success());
    assert!(!text.contains("AXA_DESTROY_DATA"), "{text}");
}

// The commands below connect, so they need a PostgreSQL database named by `DB_URL`
// (`cargo test -- --ignored`, as the other database tests do). They run the binary the way an
// operator does, so `App::run` and `App::db` are exercised end to end (CRM-T292, round 11).

/// The binary in development against the test database, with the guard on destructive commands open.
fn operate(args: &[&str]) -> Output {
    let url = std::env::var("DB_URL").expect("DB_URL names a PostgreSQL database");
    run(
        args,
        &[
            ("APP_ENV", "development"),
            ("AXA_DESTROY_DATA", "true"),
            ("DB_URL", &url),
        ],
    )
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The migration lines of `db status`, without the log lines the binary also prints.
fn migration_lines(output: &Output) -> Vec<String> {
    out(output)
        .lines()
        .filter(|line| line.starts_with("applied") || line.starts_with("pending"))
        .map(str::to_string)
        .collect()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
fn db_status_names_the_baseline_after_a_migrate() {
    let migrated = operate(&["db", "migrate"]);
    assert!(migrated.status.success(), "{}", err(&migrated));
    let status = operate(&["db", "status"]);
    assert!(status.status.success(), "{}", err(&status));
    let lines = migration_lines(&status);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("applied") && l.contains("baseline")),
        "{lines:?}"
    );
}

#[test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
fn db_down_says_there_is_no_down_migration_and_changes_nothing() {
    let before = migration_lines(&operate(&["db", "status"]));
    assert!(!before.is_empty());
    let refused = operate(&["db", "down", "1"]);
    assert!(!refused.status.success());
    let text = err(&refused);
    assert!(text.contains("no down migration"), "{text}");
    assert_eq!(migration_lines(&operate(&["db", "status"])), before);
}

#[test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
fn db_reset_and_truncate_leave_a_migrated_database() {
    for command in ["reset", "truncate"] {
        let done = operate(&["db", command]);
        assert!(done.status.success(), "db {command}: {}", err(&done));
    }
    let lines = migration_lines(&operate(&["db", "status"]));
    assert!(lines.iter().any(|l| l.contains("baseline")), "{lines:?}");
}

#[test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
fn task_lists_what_can_be_run_and_refuses_one_it_does_not_have() {
    let listed = operate(&["task"]);
    assert!(listed.status.success(), "{}", err(&listed));
    let text = out(&listed);
    for name in [
        "seed",
        "rotate_field_keys",
        "orphan_files",
        "export_attachments",
        "stream_audit",
        "publish_events",
    ] {
        assert!(text.contains(name), "{name} is not listed: {text}");
    }
    let unknown = operate(&["task", "no_such_task"]);
    assert!(!unknown.status.success());
}

/// `task orphan_files` lists a file nothing names, and refuses `apply:yes` when not one stored file
/// is named by an attachment, as a directory paired with another database would look (CRM-T325).
#[test]
#[serial]
#[ignore = "requires PostgreSQL (DB_URL); run with `cargo test -- --ignored`"]
fn orphan_files_lists_and_will_not_clear_a_directory_it_does_not_recognise() {
    let dir = std::env::temp_dir().join(format!("crm-orphans-{}", uuid::Uuid::new_v4()));
    let key = "ab34f1c2-0000-4000-8000-00000000000f";
    let file = dir.join("ab").join(key);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"left").unwrap();
    // Older than the hour an upload under way may take.
    let old = std::time::SystemTime::now() - std::time::Duration::from_hours(2);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let url = std::env::var("DB_URL").expect("DB_URL names a PostgreSQL database");
    let dir_text = dir.to_string_lossy().to_string();
    let env = [
        ("APP_ENV", "development"),
        ("DB_URL", url.as_str()),
        (
            "CONTACT_RELATIONSHIP_MANAGEMENT_ATTACHMENT_DIR",
            dir_text.as_str(),
        ),
    ];
    let listed = run(&["task", "orphan_files"], &env);
    assert!(listed.status.success(), "{}", err(&listed));
    assert!(
        out(&listed).contains(&format!("stored file {key}")),
        "{}",
        out(&listed)
    );
    let applied = run(&["task", "orphan_files", "apply:yes"], &env);
    assert!(!applied.status.success(), "{}", out(&applied));
    assert!(
        format!("{}{}", out(&applied), err(&applied)).contains("another database"),
        "{}",
        err(&applied)
    );
    assert!(file.exists(), "nothing is removed");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `check` refuses what a start refuses, for each check a start makes without connecting.
#[test]
#[serial]
fn check_refuses_what_a_start_would_refuse() {
    const P: &str = "CONTACT_RELATIONSHIP_MANAGEMENT_";
    let base = [
        ("APP_ENV", "production".to_string()),
        (
            "DB_URL",
            "postgres://crm:crm@db.invalid:5432/crm?sslmode=require".to_string(),
        ),
        (
            "CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL",
            "rediss://redis.example.com:6379".to_string(),
        ),
        (
            "CONTACT_RELATIONSHIP_MANAGEMENT_REQUIRE_AUTH",
            "1".to_string(),
        ),
        (
            "CONTACT_RELATIONSHIP_MANAGEMENT_DEPLOYMENT_ID",
            "acme-prod".to_string(),
        ),
        (
            "CONTACT_RELATIONSHIP_MANAGEMENT_CURSOR_SECRET",
            "a-cursor-secret-of-thirty-two-bytes!".to_string(),
        ),
    ];
    // Run `check` with the good settings, `name` set to `value` or, when `None`, unset.
    let check = |change: &[(String, Option<&str>)]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_contact-relationship-management"));
        command.env_clear().arg("check");
        for (name, value) in &base {
            command.env(name, value);
        }
        for (name, value) in change {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        command.output().expect("the binary runs")
    };
    let good = check(&[]);
    assert!(
        good.status.success(),
        "{}",
        String::from_utf8_lossy(&good.stderr)
    );
    for (setting, value) in [
        ("REQUIRE_AUTH", Some("0")),
        ("REDIS_URL", None),
        ("REDIS_URL", Some("not a url")),
        ("DEPLOYMENT_ID", None),
        ("CURSOR_SECRET", None),
        ("ABAC_POLICY", Some("{")),
        ("REQUIRE_FIELD_ENCRYPTION", Some("1")),
        ("RATE_LIMIT_PER_MIN", Some("many")),
        ("AUTH_FAIL_WINDOW_SECS", Some("soon")),
        (
            "PERSON_SERVICE_URL",
            Some("https://person.elsewhere.example"),
        ),
        ("PUBLIC_URL", Some("https://crm.example.com")),
    ] {
        let name = format!("{P}{setting}");
        let mut change = vec![(name.clone(), value)];
        if setting == "PERSON_SERVICE_URL" {
            change.push((format!("{P}OUTBOUND_HOSTS"), Some("mail.declared.example")));
        }
        let refused = check(&change);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&refused.stdout),
            String::from_utf8_lossy(&refused.stderr)
        );
        assert!(!refused.status.success(), "{name}={value:?} passed: {text}");
    }
    let refused = check(&[("LOCKOUT_CLIENT_ADDRESS_AFTER_COUNT".to_string(), Some("x"))]);
    assert!(!refused.status.success(), "the address lockout passed");
}
