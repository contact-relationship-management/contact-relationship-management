//! Prometheus metrics for the CRM service.
//!
//! A process-wide [`Registry`](prometheus::Registry) with lifecycle
//! counters plus live gauges (open deals, open tickets, jobs, the audit
//! stream), rendered at `GET /metrics.prom`.

use std::sync::{Mutex, OnceLock, PoisonError};

use prometheus::{Counter, Encoder, Gauge, IntCounterVec, IntGauge, Opts, Registry, TextEncoder};

/// Content type for the Prometheus text-exposition format.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4";

/// Process-wide registry and the CRM metric handles.
pub struct Metrics {
    /// The underlying registry.
    pub registry: Registry,
    /// Leads captured.
    pub lead_captured_total: Counter,
    /// Leads converted.
    pub lead_converted_total: Counter,
    /// Deals won.
    pub deal_won_total: Counter,
    /// Deals lost.
    pub deal_lost_total: Counter,
    /// Nurture steps sent (simulated).
    pub nurture_step_sent_total: Counter,
    /// SLA breaches recorded by the sweep.
    pub sla_breached_total: Counter,
    /// Changes that succeeded without an audit row, on a route not listed as making none
    /// (CRM-T343). Anything but zero is a defect.
    pub writes_without_audit_total: Counter,
    /// 1 when `deals_open` and `tickets_open` were read from the database for this scrape; 0 when
    /// the read failed, and then they say nothing.
    pub record_counts_read: IntGauge,
    /// Live gauge: open deals.
    pub deals_open: IntGauge,
    /// Live gauge: open + pending tickets.
    pub tickets_open: IntGauge,
    /// 1 when the job gauges below were read from the queue for this scrape; 0 when this process
    /// has no queue or the read failed, and then they say nothing (CRM-T384).
    pub job_queue_counts_read: IntGauge,
    /// Jobs stopped after losing their worker, waiting for a person.
    pub jobs_needs_review: IntGauge,
    /// Jobs that failed and are not yet deleted by retention.
    pub jobs_failed: IntGauge,
    /// Jobs ready to run now.
    pub jobs_ready: IntGauge,
    /// Seconds the oldest ready job has waited; rising means jobs are not being run.
    pub jobs_oldest_ready_seconds: Gauge,
    /// Outbound TLS key exchanges completed on the process provider, by group (CRM-R112).
    pub tls_key_exchanges_total: IntCounterVec,
    /// 1 when the SIEM audit-stream backlog gauges below were read; 0 when streaming has never run
    /// and no receiver is configured here, or the read failed (CRM-T281).
    pub audit_stream_backlog_read: IntGauge,
    /// Audit rows in `audit_logs` not yet accepted by the SIEM receiver (CRM-T281).
    pub audit_stream_backlog_rows: IntGauge,
    /// Age in seconds of the oldest audit row waiting for the SIEM receiver (CRM-T281).
    pub audit_stream_lag_seconds: Gauge,
    tls_sync: Mutex<()>,
}

/// Backlog of unsent SIEM audit rows read for a scrape (CRM-T281).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AuditStreamBacklog {
    /// Rows with `audit_logs.id > audit_stream.last_id`.
    pub pending_rows: i64,
    /// Age in seconds of the oldest unsent row (`0.0` when none wait).
    pub oldest_pending_seconds: f64,
}

/// The open records a scrape shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordCounts {
    /// Open deals.
    pub deals_open: i64,
    /// Open and pending tickets.
    pub tickets_open: i64,
}

/// The job counts a scrape shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JobCounts {
    /// Waiting for a person.
    pub needs_review: i64,
    /// Failed.
    pub failed: i64,
    /// Ready to run.
    pub ready: i64,
    /// Seconds the oldest ready job has waited.
    pub oldest_ready_seconds: f64,
}

impl Metrics {
    /// Construct the metric set into a fresh registry. The `.expect`s
    /// are infallible: static opts, empty registry.
    #[expect(
        clippy::expect_used,
        reason = "static options and a fresh registry cannot fail"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "registers all static Prometheus metrics in one place"
    )]
    fn new() -> Self {
        let registry = Registry::new();
        let counter = |name: &str, help: &str| {
            Counter::with_opts(Opts::new(name, help)).expect("static counter opts are always valid")
        };
        let gauge = |name: &str, help: &str| {
            IntGauge::with_opts(Opts::new(name, help)).expect("static gauge opts are always valid")
        };
        let lead_captured_total = counter("lead_captured_total", "Total leads captured.");
        let lead_converted_total = counter("lead_converted_total", "Total leads converted.");
        let deal_won_total = counter("deal_won_total", "Total deals won.");
        let deal_lost_total = counter("deal_lost_total", "Total deals lost.");
        let nurture_step_sent_total =
            counter("nurture_step_sent_total", "Total nurture steps sent.");
        let sla_breached_total = counter("sla_breached_total", "Total SLA breaches recorded.");
        let writes_without_audit_total = counter(
            "writes_without_audit_total",
            "Changes that succeeded without an audit row on a route not listed as making none; \
             anything but zero is a defect.",
        );
        let record_counts_read = gauge(
            "record_counts_read",
            "1 when deals_open and tickets_open were read from the database for this scrape; 0 \
             when the read failed.",
        );
        let deals_open = gauge("deals_open", "Deals currently open.");
        let tickets_open = gauge("tickets_open", "Tickets currently open or pending.");
        let job_queue_counts_read = gauge(
            "job_queue_counts_read",
            "1 when the jobs_* gauges were read from the queue for this scrape; 0 when this process \
             has no queue or the read failed.",
        );
        let jobs_needs_review = gauge(
            "jobs_needs_review",
            "Jobs stopped after losing their worker, waiting for a person.",
        );
        let jobs_failed = gauge(
            "jobs_failed",
            "Jobs that failed, until retention deletes them.",
        );
        let jobs_ready = gauge("jobs_ready", "Jobs ready to run now.");
        let jobs_oldest_ready_seconds = Gauge::with_opts(Opts::new(
            "jobs_oldest_ready_seconds",
            "Seconds the oldest ready job has waited.",
        ))
        .expect("static gauge opts are always valid");
        let tls_key_exchanges_total = IntCounterVec::new(
            Opts::new(
                "tls_key_exchanges_total",
                "Outbound TLS key exchanges completed on the process provider, by group.",
            ),
            &["group"],
        )
        .expect("static counter vec opts are always valid");
        // Touch the preferred hybrid group so `# TYPE tls_key_exchanges_total counter` is always
        // emitted even before the first outbound TLS connection.
        let _ = tls_key_exchanges_total.with_label_values(&["X25519MLKEM768"]);
        let audit_stream_backlog_read = gauge(
            "audit_stream_backlog_read",
            "1 when the audit_stream_* gauges were read; 0 when audit streaming has not run and \
             has no receiver configured here, or the read failed.",
        );
        let audit_stream_backlog_rows = gauge(
            "audit_stream_backlog_rows",
            "Audit rows not yet accepted by the SIEM receiver.",
        );
        let audit_stream_lag_seconds = Gauge::with_opts(Opts::new(
            "audit_stream_lag_seconds",
            "Seconds since the oldest unsent audit row was written.",
        ))
        .expect("static gauge opts are always valid");
        let collectors: [Box<dyn prometheus::core::Collector>; 19] = [
            Box::new(lead_captured_total.clone()),
            Box::new(lead_converted_total.clone()),
            Box::new(deal_won_total.clone()),
            Box::new(deal_lost_total.clone()),
            Box::new(nurture_step_sent_total.clone()),
            Box::new(sla_breached_total.clone()),
            Box::new(writes_without_audit_total.clone()),
            Box::new(record_counts_read.clone()),
            Box::new(deals_open.clone()),
            Box::new(tickets_open.clone()),
            Box::new(job_queue_counts_read.clone()),
            Box::new(jobs_needs_review.clone()),
            Box::new(jobs_failed.clone()),
            Box::new(jobs_ready.clone()),
            Box::new(jobs_oldest_ready_seconds.clone()),
            Box::new(tls_key_exchanges_total.clone()),
            Box::new(audit_stream_backlog_read.clone()),
            Box::new(audit_stream_backlog_rows.clone()),
            Box::new(audit_stream_lag_seconds.clone()),
        ];
        for collector in collectors {
            registry
                .register(collector)
                .expect("registering a freshly-constructed collector cannot fail");
        }
        Self {
            registry,
            lead_captured_total,
            lead_converted_total,
            deal_won_total,
            deal_lost_total,
            nurture_step_sent_total,
            sla_breached_total,
            writes_without_audit_total,
            record_counts_read,
            deals_open,
            tickets_open,
            job_queue_counts_read,
            jobs_needs_review,
            jobs_failed,
            jobs_ready,
            jobs_oldest_ready_seconds,
            tls_key_exchanges_total,
            audit_stream_backlog_read,
            audit_stream_backlog_rows,
            audit_stream_lag_seconds,
            tls_sync: Mutex::new(()),
        }
    }

    /// Copy the cumulative TLS key-exchange counts from [`crate::tls::key_exchanges`] into
    /// [`Self::tls_key_exchanges_total`].
    pub fn sync_tls_key_exchanges(&self) {
        let _guard = self.tls_sync.lock().unwrap_or_else(PoisonError::into_inner);
        for (group, total) in crate::tls::key_exchanges() {
            let counter = self
                .tls_key_exchanges_total
                .with_label_values(&[group.as_str()]);
            if let Some(delta) = total.checked_sub(counter.get())
                && delta > 0
            {
                counter.inc_by(delta);
            }
        }
    }

    /// Show the open records counted for this scrape, or that none were counted.
    pub fn set_record_counts(&self, counts: Option<RecordCounts>) {
        self.record_counts_read.set(i64::from(counts.is_some()));
        let shown = counts.unwrap_or(RecordCounts {
            deals_open: 0,
            tickets_open: 0,
        });
        self.deals_open.set(shown.deals_open);
        self.tickets_open.set(shown.tickets_open);
    }

    /// Show the job counts read for this scrape, or that none were read. With none, the job
    /// gauges go to zero and `job_queue_counts_read` says they are not a reading (CRM-T384).
    pub fn set_job_counts(&self, counts: Option<JobCounts>) {
        self.job_queue_counts_read.set(i64::from(counts.is_some()));
        let shown = counts.unwrap_or(JobCounts {
            needs_review: 0,
            failed: 0,
            ready: 0,
            oldest_ready_seconds: 0.0,
        });
        self.jobs_needs_review.set(shown.needs_review);
        self.jobs_failed.set(shown.failed);
        self.jobs_ready.set(shown.ready);
        self.jobs_oldest_ready_seconds
            .set(shown.oldest_ready_seconds);
    }

    /// Show the SIEM audit-stream backlog read for this scrape, or mark it unread when no cursor
    /// exists or the database read failed (CRM-T281).
    pub fn set_audit_stream_backlog(&self, backlog: Option<AuditStreamBacklog>) {
        self.audit_stream_backlog_read
            .set(i64::from(backlog.is_some()));
        let shown = backlog.unwrap_or(AuditStreamBacklog {
            pending_rows: 0,
            oldest_pending_seconds: 0.0,
        });
        self.audit_stream_backlog_rows.set(shown.pending_rows);
        self.audit_stream_lag_seconds
            .set(shown.oldest_pending_seconds);
    }

    /// The process-wide metrics, initialised on first access.
    #[must_use]
    pub fn global() -> &'static Self {
        static METRICS: OnceLock<Metrics> = OnceLock::new();
        METRICS.get_or_init(Self::new)
    }

    /// Render the registry in Prometheus text-exposition format.
    ///
    /// # Panics
    ///
    /// Not in practice: the text encoder writes into a `Vec` and
    /// produces valid UTF-8.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "the text encoder writes UTF-8 to a Vec, which cannot fail"
    )]
    pub fn render(&self) -> String {
        self.sync_tls_key_exchanges();
        let encoder = TextEncoder::new();
        let mut buf = Vec::new();
        encoder
            .encode(&self.registry.gather(), &mut buf)
            .expect("text encoder writes to a Vec which never fails");
        String::from_utf8(buf).expect("Prometheus text encoder produces UTF-8")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counters and gauges register and render in valid exposition
    /// format.
    #[test]
    fn render_yields_valid_prometheus_text() {
        let m = Metrics::global();
        m.lead_captured_total.inc();
        m.deals_open.set(7);
        let body = m.render();
        assert!(body.contains("# TYPE lead_captured_total counter"));
        assert!(body.contains("# TYPE deals_open gauge"));
        assert!(body.contains("deals_open 7"));
    }

    /// The example alert rules name only metrics this service registers: a renamed metric would
    /// otherwise leave a rule that can never fire.
    #[test]
    fn the_example_alert_rules_name_registered_metrics() {
        let rules = include_str!("../config/prometheus-alerts.example.yml");
        let body = Metrics::global().render();
        let mut named = 0;
        for line in rules.lines() {
            let Some(expr) = line.trim_start().strip_prefix("expr:") else {
                continue;
            };
            for word in expr.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                if word.contains('_') {
                    named += 1;
                    assert!(
                        body.contains(&format!("# TYPE {word} ")),
                        "{word} is in an alert rule and is not a metric of this service"
                    );
                }
            }
        }
        assert!(named >= 5, "the rules were not read: {named} metric names");
    }

    /// CRM-T384: job counts that were read are shown and marked as a reading; with none read,
    /// the gauges are zero and marked as not one, so a zero is never taken for "nothing waits".
    #[test]
    fn job_counts_are_shown_only_as_a_reading() {
        let m = Metrics::global();
        m.set_job_counts(Some(JobCounts {
            needs_review: 2,
            failed: 3,
            ready: 5,
            oldest_ready_seconds: 61.5,
        }));
        let body = m.render();
        for line in [
            "job_queue_counts_read 1",
            "jobs_needs_review 2",
            "jobs_failed 3",
            "jobs_ready 5",
            "jobs_oldest_ready_seconds 61.5",
        ] {
            assert!(body.lines().any(|l| l == line), "{line} not in:\n{body}");
        }
        m.set_job_counts(None);
        let body = m.render();
        for line in [
            "job_queue_counts_read 0",
            "jobs_needs_review 0",
            "jobs_failed 0",
        ] {
            assert!(body.lines().any(|l| l == line), "{line} not in:\n{body}");
        }
    }

    /// CRM-T281: audit stream backlog gauges are marked read only when a cursor reading exists.
    #[test]
    fn audit_stream_backlog_is_shown_only_as_a_reading() {
        let m = Metrics::global();
        m.set_audit_stream_backlog(Some(AuditStreamBacklog {
            pending_rows: 42,
            oldest_pending_seconds: 120.5,
        }));
        let body = m.render();
        for line in [
            "audit_stream_backlog_read 1",
            "audit_stream_backlog_rows 42",
            "audit_stream_lag_seconds 120.5",
        ] {
            assert!(body.lines().any(|l| l == line), "{line} not in:\n{body}");
        }
        m.set_audit_stream_backlog(None);
        let body = m.render();
        for line in [
            "audit_stream_backlog_read 0",
            "audit_stream_backlog_rows 0",
            "audit_stream_lag_seconds 0",
        ] {
            assert!(body.lines().any(|l| l == line), "{line} not in:\n{body}");
        }
    }
}
