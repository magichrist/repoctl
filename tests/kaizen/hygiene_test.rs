//! Baseline hygiene: stable fingerprints, metric-tolerant legacy matching,
//! fixed-entry pruning, and exception lifecycle reporting.

use repoctl::config::schema::Policies;
use repoctl::error::Severity;
use repoctl::kaizen::{baseline, ratchet};
use repoctl::model::{
    finding_matches_baseline_entry, make_fingerprint, make_stable_fingerprint, Baseline,
    BaselineEntry, Finding, ScopedException,
};
use tempfile::TempDir;

fn entry(rule_id: &str, path: &str, message: &str, first_seen: &str) -> BaselineEntry {
    BaselineEntry {
        rule_id: rule_id.to_string(),
        fingerprint: make_fingerprint(rule_id, path, message),
        path: path.to_string(),
        severity: Severity::Medium,
        message: message.to_string(),
        first_seen: first_seen.to_string(),
    }
}

#[test]
fn stable_fingerprint_ignores_metric_changes_but_keeps_identity() {
    let a = make_stable_fingerprint(
        "KZN-SRC-002",
        "src/a.rs",
        Some(10),
        "Function 'build' spans 344 lines (max_function_lines 80)",
    );
    let b = make_stable_fingerprint(
        "KZN-SRC-002",
        "src/a.rs",
        Some(10),
        "Function 'build' spans 350 lines (max_function_lines 80)",
    );
    let other = make_stable_fingerprint(
        "KZN-SRC-002",
        "src/a.rs",
        Some(10),
        "Function 'parse' spans 350 lines (max_function_lines 80)",
    );
    assert_eq!(a, b);
    assert_ne!(a, other);
}

#[test]
fn legacy_baseline_matches_metric_churn_without_editing_baseline() {
    let old_message = "Function 'build' spans 344 lines (max_function_lines 80)";
    let new_message = "Function 'build' spans 350 lines (max_function_lines 80)";
    let stored = entry("KZN-SRC-002", "src/a.rs", old_message, "2026-01-01");
    let current = Finding::new(
        "KZN-SRC-002",
        repoctl::model::RuleCategory::Source,
        Severity::Medium,
        "src/a.rs",
        new_message,
    )
    .with_line(10);

    assert!(finding_matches_baseline_entry(&current, &stored));
    assert_ne!(current.fingerprint, stored.fingerprint);

    let mut baseline = Baseline::default();
    baseline.entries.push(stored);
    let report = ratchet::apply(vec![current], &baseline, &Policies::default(), &[]);
    assert!(report.passed);
    assert_eq!(report.baseline_count, 1);
    assert_eq!(report.new_violations, 0);
    assert_eq!(report.stale_baseline_entries, 0);
}

#[test]
fn prune_fixed_removes_only_fixed_entries_and_preserves_first_seen() {
    let tmp = TempDir::new().unwrap();
    let retained = entry(
        "KZN-SRC-002",
        "src/a.rs",
        "Function 'build' spans 344 lines (max_function_lines 80)",
        "2026-01-01",
    );
    let fixed = entry(
        "KZN-SRC-002",
        "src/b.rs",
        "Function 'old' spans 90 lines (max_function_lines 80)",
        "2026-02-01",
    );
    let initial = Baseline {
        entries: vec![retained.clone(), fixed.clone()],
        ..Default::default()
    };
    baseline::save(tmp.path(), &initial).unwrap();

    let current = Finding::new(
        "KZN-SRC-002",
        repoctl::model::RuleCategory::Source,
        Severity::Medium,
        "src/a.rs",
        "Function 'build' spans 350 lines (max_function_lines 80)",
    )
    .with_line(10);
    let removed = baseline::prune_fixed(tmp.path(), &[current]).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].path, "src/b.rs");

    let after = baseline::load(tmp.path()).unwrap();
    assert_eq!(after.entries.len(), 1);
    assert_eq!(after.entries[0].first_seen, "2026-01-01");
    assert_eq!(after.entries[0].path, "src/a.rs");
}

#[test]
fn ratchet_reports_stale_entries_and_expired_exceptions() {
    let mut baseline = Baseline::default();
    baseline.entries.push(entry(
        "KZN-SRC-002",
        "src/gone.rs",
        "Function 'old' spans 90 lines (max_function_lines 80)",
        "2026-01-01",
    ));
    let policies = Policies {
        exceptions: vec![ScopedException {
            rule_id: "KZN-SRC-002".to_string(),
            path: "src/*.rs".to_string(),
            reason: "temporary".to_string(),
            owner: "alice".to_string(),
            expires: Some("2020-01-01".to_string()),
        }],
        ..Default::default()
    };
    let report = ratchet::apply(vec![], &baseline, &policies, &[]);
    assert_eq!(report.stale_baseline_entries, 1);
    assert_eq!(report.expired_exceptions, 1);
    assert!(report.passed);
}

#[test]
fn refresh_preserves_first_seen_across_legacy_fingerprints() {
    let tmp = TempDir::new().unwrap();
    let old_message = "Function 'build' spans 344 lines (max_function_lines 80)";
    let initial = Baseline {
        entries: vec![entry("KZN-SRC-002", "src/a.rs", old_message, "2025-05-05")],
        ..Default::default()
    };
    baseline::save(tmp.path(), &initial).unwrap();

    let current = Finding::new(
        "KZN-SRC-002",
        repoctl::model::RuleCategory::Source,
        Severity::Medium,
        "src/a.rs",
        "Function 'build' spans 350 lines (max_function_lines 80)",
    )
    .with_line(10);
    let refreshed = baseline::refresh(tmp.path(), std::slice::from_ref(&current)).unwrap();
    assert_eq!(refreshed.entries.len(), 1);
    assert_eq!(refreshed.entries[0].first_seen, "2025-05-05");
    assert_eq!(refreshed.entries[0].fingerprint, current.fingerprint);
}
