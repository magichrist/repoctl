use std::collections::BTreeSet;

use repoctl::config::schema::{Config, Policies};
use repoctl::error::Severity;
use repoctl::kaizen::baseline;
use repoctl::kaizen::ratchet::{apply, collect_findings, evaluate};
use repoctl::model::{Baseline, BaselineEntry, BaselineStatus, Finding, Project, ScopedException};
use tempfile::TempDir;

fn make_finding(rule_id: &str, path: &str, message: &str, baseline_eligible: bool) -> Finding {
    let mut f = Finding::new(
        rule_id,
        repoctl::model::RuleCategory::Source,
        Severity::Medium,
        path,
        message,
    );
    f.baseline_eligible = baseline_eligible;
    f
}

fn default_policies() -> Policies {
    Policies {
        kaizen: repoctl::config::schema::KaizenPolicy {
            enabled: true,
            ratchet: true,
            reject_new_violations: true,
            strict_on_commit: true,
        },
        ..Policies::default()
    }
}

fn default_config() -> Config {
    Config::default()
}

fn empty_project() -> Project {
    Project {
        root: std::path::PathBuf::from("/tmp/test"),
        name: "test".to_string(),
        languages: vec![],
        packages: vec![],
        workspaces: vec![],
        files: vec![],
        counts: Default::default(),
        excluded: vec![],
    }
}

#[test]
fn ratchet_new_violation_fails_when_reject_new() {
    let policies = default_policies();
    let baseline = Baseline::default();
    let findings = vec![make_finding(
        "KZN-STR-001",
        "src/accidental.log",
        "accidental log file",
        true,
    )];
    let report = apply(findings, &baseline, &policies, &[]);
    assert!(!report.passed, "new violation should fail");
    assert_eq!(report.new_violations, 1);
    assert_eq!(report.baseline_count, 0);
    assert_eq!(report.findings[0].baseline_status, BaselineStatus::New);
}

#[test]
fn ratchet_baseline_violation_passes() {
    let policies = default_policies();
    let mut baseline = Baseline::default();
    baseline.entries.push(BaselineEntry {
        rule_id: "KZN-STR-001".to_string(),
        fingerprint: repoctl::model::make_fingerprint("KZN-STR-001", "src/known.log", "known log"),
        path: "src/known.log".to_string(),
        severity: Severity::Medium,
        message: "known log".to_string(),
        first_seen: "2026-01-01".to_string(),
    });
    let findings = vec![make_finding(
        "KZN-STR-001",
        "src/known.log",
        "known log",
        true,
    )];
    let report = apply(findings, &baseline, &policies, &[]);
    assert!(report.passed, "baseline violation should pass");
    assert_eq!(report.baseline_count, 1);
    assert_eq!(report.findings[0].baseline_status, BaselineStatus::Baseline);
}

#[test]
fn ratchet_fixed_violation_disappears() {
    let policies = default_policies();
    let mut baseline = Baseline::default();
    baseline.entries.push(BaselineEntry {
        rule_id: "KZN-STR-001".to_string(),
        fingerprint: "fp-fixed".to_string(),
        path: "fixed.txt".to_string(),
        severity: Severity::Medium,
        message: "was here".to_string(),
        first_seen: "2026-01-01".to_string(),
    });
    let findings: Vec<Finding> = vec![];
    let report = apply(findings, &baseline, &policies, &[]);
    assert!(report.passed);
    assert_eq!(report.fixed_violations, 1);
}

#[test]
fn ratchet_critical_security_always_fails() {
    let policies = default_policies();
    // Critical finding baselined — should still fail
    let mut baseline = Baseline::default();
    baseline.entries.push(BaselineEntry {
        rule_id: "KZN-SEC-001".to_string(),
        fingerprint: "fp-secret".to_string(),
        path: "src/secret.env".to_string(),
        severity: Severity::Critical,
        message: "hardcoded secret".to_string(),
        first_seen: "2026-01-01".to_string(),
    });
    let mut finding = make_finding("KZN-SEC-001", "src/secret.env", "hardcoded secret", false);
    finding.baseline_status = BaselineStatus::AlwaysFail;
    let report = apply(vec![finding], &baseline, &policies, &[]);
    assert!(
        !report.passed,
        "critical security always fails even if baselined"
    );
    assert_eq!(
        report.findings[0].baseline_status,
        BaselineStatus::AlwaysFail
    );
}

#[test]
fn ratchet_scoped_exception_exempts_new_violation() {
    let policies = default_policies();
    let baseline = Baseline::default();
    let finding = make_finding("KZN-STR-001", "src/legacy.log", "legacy log", true);
    let exceptions = vec![ScopedException {
        rule_id: "KZN-STR-001".to_string(),
        path: "src/legacy.log".to_string(),
        reason: "legacy migration in progress".to_string(),
        owner: "team-a".to_string(),
        expires: None,
    }];
    let report = apply(vec![finding], &baseline, &policies, &exceptions);
    // Exception is recorded; new violation count excludes excepted findings
    assert_eq!(
        report.new_violations, 0,
        "excepted new violation should not count"
    );
    assert!(report.passed);
    assert_eq!(
        report.findings[0].exception.as_deref(),
        Some("legacy migration in progress (owner: team-a)")
    );
}

#[test]
fn ratchet_expired_exception_is_ignored() {
    let policies = default_policies();
    let baseline = Baseline::default();
    let finding = make_finding("KZN-STR-001", "src/expired.log", "expired exception", true);
    let exceptions = vec![ScopedException {
        rule_id: "KZN-STR-001".to_string(),
        path: "src/expired.log".to_string(),
        reason: "expired".to_string(),
        owner: "nobody".to_string(),
        expires: Some("2000-01-01".to_string()),
    }];
    let report = apply(vec![finding], &baseline, &policies, &exceptions);
    assert!(!report.passed, "expired exception should not exempt");
    assert_eq!(report.new_violations, 1);
    assert!(report.findings[0].exception.is_none());
}

#[test]
fn ratchet_glob_exception_matches_path() {
    let policies = default_policies();
    let baseline = Baseline::default();
    let finding = make_finding("KZN-STR-001", "src/legacy/old.log", "legacy log", true);
    let exceptions = vec![ScopedException {
        rule_id: "KZN-STR-001".to_string(),
        path: "src/legacy/**".to_string(),
        reason: "legacy directory".to_string(),
        owner: "team-a".to_string(),
        expires: None,
    }];
    let report = apply(vec![finding], &baseline, &policies, &exceptions);
    assert_eq!(report.new_violations, 0, "glob exception should match");
    assert!(report.passed);
}

#[test]
fn ratchet_kaizen_disabled_only_critical_fails() {
    let mut policies = default_policies();
    policies.kaizen.enabled = false;
    let baseline = Baseline::default();
    // Non-critical new violation should pass when kaizen disabled
    let findings = vec![make_finding("KZN-STR-001", "src/new.log", "new log", true)];
    let report = apply(findings, &baseline, &policies, &[]);
    assert!(report.passed, "kaizen disabled: non-critical passes");
    // Critical security still fails
    let mut crit = make_finding("KZN-SEC-001", "src/key.pem", "private key", false);
    crit.baseline_status = BaselineStatus::AlwaysFail;
    let report = apply(vec![crit], &baseline, &policies, &[]);
    assert!(!report.passed, "kaizen disabled: critical still fails");
}

#[test]
fn ratchet_rules_evaluated_contains_all_rule_ids() {
    let policies = default_policies();
    let baseline = Baseline::default();
    let findings: Vec<Finding> = vec![];
    let report = apply(findings, &baseline, &policies, &[]);
    assert!(!report.rules_evaluated.is_empty());
    let set: BTreeSet<&str> = report.rules_evaluated.iter().map(|s| s.as_str()).collect();
    assert!(set.contains("KZN-STR-001"));
    assert!(set.contains("KZN-SEC-001"));
    assert!(set.contains("KZN-INV-000"));
}

#[test]
fn ratchet_never_mutates_baseline() {
    let policies = default_policies();
    let mut baseline = Baseline::default();
    baseline.entries.push(BaselineEntry {
        rule_id: "KZN-STR-001".to_string(),
        fingerprint: "fp-1".to_string(),
        path: "a.txt".to_string(),
        severity: Severity::Medium,
        message: "m".to_string(),
        first_seen: "2026-01-01".to_string(),
    });
    let before = baseline.clone();
    let findings: Vec<Finding> = vec![];
    let _report = apply(findings, &baseline, &policies, &[]);
    assert_eq!(baseline.entries.len(), before.entries.len());
    assert_eq!(baseline.version, before.version);
}

#[test]
fn collect_findings_returns_empty_for_empty_project() {
    let tmp = TempDir::new().unwrap();
    let policies = default_policies();
    let config = default_config();
    let project = empty_project();
    let findings = collect_findings(tmp.path(), &project, &config, &policies, None);
    assert!(findings.is_empty());
}

#[test]
fn evaluate_loads_baseline_and_collects() {
    let tmp = TempDir::new().unwrap();
    // Write an empty baseline so evaluate can load it
    baseline::save(tmp.path(), &Baseline::default()).unwrap();
    let policies = default_policies();
    let config = default_config();
    let project = empty_project();
    let report = evaluate(tmp.path(), &project, &config, &policies, None).unwrap();
    assert!(report.passed);
    assert!(report.findings.is_empty());
}
