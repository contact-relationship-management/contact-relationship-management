//! CRM-T373: the parsers that read outside input neither panic on hostile text nor accept
//! something they cannot write back.

use crate::hostile::Hostile;
use crate::rules::{
    custom_fields, external_links, fx, imports, record_imports, webhooks, wpm_events,
};
use crate::time::{Date, Timestamp};

/// Enough to reach each branch many times, in a few seconds of a debug build.
const ROUNDS: u32 = 5_000;

#[test]
fn csv_import_takes_any_text() {
    let seeds = [
        "name,email,company\nAda,ada@example.test,Engines\n",
        "\u{feff}display_name;email\r\n\"Lovelace, Ada\",\"a\"\"b@x.test\"\r\n",
        "name,email,given_name,family_name,job_title\nA,a@b.test,A,B,C\n,,,,\nshort\n",
        "name,organization_ref\nAcme,organization:00000000-0000-4000-8000-000000000001\n",
    ];
    let mut hostile = Hostile::new(364);
    let mut read = Vec::new();
    for _ in 0..ROUNDS {
        let text = hostile.text(&seeds);
        let Ok(table) = imports::parse(&text) else {
            continue;
        };
        read.push(());
        assert!(table.rows.len() <= imports::MAX_ROWS, "{text:?}");
        let width = table.headers.len();
        let lead = imports::resolve(&imports::suggest(&table.headers), &table.headers);
        let contact = record_imports::resolve_contact(
            &record_imports::suggest_contact(&table.headers),
            &table.headers,
        );
        let account = record_imports::resolve_account(
            &record_imports::suggest_account(&table.headers),
            &table.headers,
        );
        for cells in &table.rows {
            if let Ok(columns) = &lead
                && let Ok(row) = imports::judge(cells, columns, width)
            {
                assert!(
                    !row.name.is_empty() && !row.name.contains(['\n', '\r']),
                    "{text:?}"
                );
            }
            if let Ok(columns) = &contact
                && let Ok(row) = record_imports::judge_contact(cells, columns, width)
            {
                assert!(!row.name.is_empty() && !row.email.is_empty(), "{text:?}");
            }
            if let Ok(columns) = &account {
                let _ = record_imports::judge_account(cells, columns, width);
            }
        }
    }
    assert!(
        read.len() > 1_000,
        "too few inputs got past the reader: {}",
        read.len()
    );
}

#[test]
fn a_rate_that_is_read_is_written_back_the_same() {
    let seeds = [
        "1.27",
        "0.000000001",
        "999999.999999999",
        "1",
        "0",
        "1.",
        ".5",
        "-1",
        "1e3",
    ];
    let mut hostile = Hostile::new(1);
    for _ in 0..ROUNDS {
        let text = hostile.text(&seeds);
        if let Ok(ppb) = fx::parse_rate(&text) {
            assert!(ppb > 0, "{text:?}");
            assert_eq!(fx::parse_rate(&fx::format_rate(ppb)), Ok(ppb), "{text:?}");
        }
    }
}

#[test]
fn a_date_or_time_that_is_read_is_written_back_the_same() {
    let seeds = [
        "2026-12-05",
        "2024-02-29",
        "0000-01-01",
        "9999-12-31",
        "2026-12-05T01:02:03Z",
        "2026-12-05T23:59:60.999999+14:00",
        "-262143-01-01T00:00:00Z",
    ];
    let mut hostile = Hostile::new(2);
    for _ in 0..ROUNDS {
        let text = hostile.text(&seeds);
        if let Some(day) = Date::parse_ymd(&text) {
            assert_eq!(Date::parse_ymd(&day.to_string()), Some(day), "{text:?}");
        }
        let _ = text.parse::<Date>();
        let _ = text.parse::<Timestamp>();
        if let Some(at) = Timestamp::parse_rfc3339(&text) {
            assert_eq!(
                Timestamp::parse_rfc3339(&at.to_rfc3339()),
                Some(at),
                "{text:?}"
            );
        }
    }
}

#[test]
fn an_inbound_event_is_refused_unless_its_signature_is_for_these_bytes() {
    let secret = b"hostile-input-secret";
    let body = r#"{"id":"e1","kind":"worker.hired","occurred_at":"2026-12-05T00:00:00Z","worker_ref":"worker:1","data":{"person_ref":"person:00000000-0000-4000-8000-000000000001"}}"#;
    let mut hostile = Hostile::new(3);
    let now = 1_796_000_000;
    for _ in 0..ROUNDS {
        let changed = hostile.bytes(&[body]);
        if let Ok(event) = wpm_events::parse(&changed) {
            let _ = wpm_events::decide(&event);
        }
        let header = wpm_events::sign(secret, now, body.as_bytes());
        assert_eq!(
            wpm_events::verify(secret, &header, &changed, now),
            changed == body.as_bytes()
        );
        let forged = hostile.text(&[
            &header,
            "t=1796000000,v1=00",
            "t=-9223372036854775808,v1=ff",
        ]);
        if wpm_events::verify(secret, &forged, body.as_bytes(), now) {
            // A different header may say the same thing: spacing, hex case, an unknown part.
            assert!(
                forged
                    .to_ascii_lowercase()
                    .contains(header.rsplit('=').next().unwrap_or_default()),
                "{forged:?}"
            );
        }
        let _ = wpm_events::verify(secret, &forged, body.as_bytes(), i64::MIN);
    }
}

#[test]
fn an_address_pattern_or_value_from_outside_does_not_panic() {
    let seeds = [
        "https://example.test/hook?a=1",
        "https://[::ffff:127.0.0.1]:443/",
        "https://user:pass@example.test/",
        "contact.*",
        "0aff",
        "1234.50",
        "2026-12-05",
    ];
    let mut hostile = Hostile::new(4);
    for _ in 0..ROUNDS {
        let text = hostile.text(&seeds);
        if let Ok(target) = webhooks::check_target(&text) {
            assert!(target.starts_with("https://"), "{text:?} gave {target:?}");
        }
        let _ = webhooks::check_patterns(std::slice::from_ref(&text));
        let _ = webhooks::pattern_matches(&text, "contact", "created");
        if let Some(bytes) = webhooks::unhex(&text) {
            assert_eq!(Some(bytes.len()), text.len().checked_div(2), "{text:?}");
        }
        let _ = external_links::check_url("ppm", &text);
        for kind in ["text", "number", "date", "boolean", "choice"] {
            for value in [
                serde_json::Value::String(text.clone()),
                serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
            ] {
                if let Ok(stored) =
                    custom_fields::check_value(kind, std::slice::from_ref(&text), &value)
                {
                    let _ = custom_fields::to_json(kind, &stored);
                }
            }
        }
    }
}
