use repoctl::error::Severity;
use repoctl::kaizen::report::format_kaizen_report;
use repoctl::model::{BaselineStatus, Finding, KaizenReport, RuleCategory};

fn sample_report() -> KaizenReport {
    KaizenReport {
        findings: vec![Finding {
            rule_id: "KZN-STR-001".to_string(),
            category: RuleCategory::Structure,
            severity: Severity::Medium,
            path: "src/accidental.log".to_string(),
            line: Some(42),
            message: "Accidental log file in source tree".to_string(),
            rationale: "Accidental OS/editor artifacts pollute the repository.".to_string(),
            remediation: "Delete the artifact and add a matching pattern to .gitignore."
                .to_string(),
            fingerprint: "fp1".to_string(),
            baseline_status: BaselineStatus::New,
            language: None,
            file_class: None,
            baseline_eligible: true,
            exception: None,
        }],
        baseline_count: 0,
        new_violations: 1,
        fixed_violations: 0,
        stale_baseline_entries: 0,
        expired_exceptions: 0,
        passed: false,
        rules_evaluated: vec!["KZN-STR-001".to_string(), "KZN-SEC-001".to_string()],
    }
}

#[test]
fn format_kaizen_report_includes_summary() {
    let report = sample_report();
    let text = format_kaizen_report(&report, false);
    assert!(text.contains("new: 1"));
    assert!(text.contains("baseline: 0"));
    assert!(text.contains("fixed: 0"));
    assert!(text.contains("findings: 1"));
    assert!(text.contains("rules evaluated: 2"));
}

#[test]
fn format_kaizen_report_includes_message_and_path() {
    let report = sample_report();
    let text = format_kaizen_report(&report, false);
    assert!(text.contains("src/accidental.log:42"));
    assert!(text.contains("Accidental log file in source tree"));
    assert!(text.contains("new"));
    assert!(!text.contains("KZN-"), "{text}");
}

#[test]
fn format_kaizen_report_includes_rationale_and_remediation() {
    let report = sample_report();
    let text = format_kaizen_report(&report, true);
    assert!(text.contains("rationale:"));
    assert!(text.contains("remediation:"));
}

#[test]
fn format_kaizen_report_passes_when_empty() {
    let report = KaizenReport {
        findings: vec![],
        baseline_count: 0,
        new_violations: 0,
        fixed_violations: 0,
        stale_baseline_entries: 0,
        expired_exceptions: 0,
        passed: true,
        rules_evaluated: vec![],
    };
    let text = format_kaizen_report(&report, false);
    assert!(text.contains("PASS"));
    assert!(text.contains("No findings"));
}

#[test]
fn format_kaizen_report_always_fail_note() {
    let mut report = sample_report();
    report.findings[0].baseline_status = BaselineStatus::AlwaysFail;
    report.passed = false;
    let text = format_kaizen_report(&report, false);
    assert!(text.contains("always_fail") || text.contains("Always fail"));
    assert!(text.contains("Critical or baseline-ineligible findings always fail"));
}
