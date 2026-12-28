use repoctl::error::Severity;
use repoctl::kaizen::baseline;
use repoctl::model::{Baseline, Finding};
use tempfile::TempDir;

fn write_baseline(tmp: &TempDir, content: &str) {
    let path = tmp.path().join(".repoctl/baseline.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, content).unwrap();
}

#[test]
fn baseline_load_missing_returns_default() {
    let tmp = TempDir::new().unwrap();
    let b = baseline::load(tmp.path()).unwrap();
    assert_eq!(b.version, 1);
    assert!(b.entries.is_empty());
}

#[test]
fn baseline_load_malformed_returns_configuration_error() {
    let tmp = TempDir::new().unwrap();
    write_baseline(&tmp, "{ not valid json ");
    let err = baseline::load(tmp.path()).unwrap_err();
    assert!(err.to_string().contains("invalid JSON"));
}

#[test]
fn baseline_load_wrong_version_errors() {
    let tmp = TempDir::new().unwrap();
    write_baseline(
        &tmp,
        r#"{"version": 2, "generated_by": "repoctl", "entries": []}"#,
    );
    let err = baseline::load(tmp.path()).unwrap_err();
    assert!(err.to_string().contains("unsupported baseline version"));
}

#[test]
fn baseline_save_and_load_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let mut b = Baseline::default();
    b.entries.push(repoctl::model::BaselineEntry {
        rule_id: "KZN-SRC-001".to_string(),
        fingerprint: "abc123".to_string(),
        path: "src/main.rs".to_string(),
        severity: Severity::Medium,
        message: "File too long".to_string(),
        first_seen: "2026-01-01".to_string(),
    });
    baseline::save(tmp.path(), &b).unwrap();
    let loaded = baseline::load(tmp.path()).unwrap();
    assert_eq!(loaded.entries.len(), 1);
    assert_eq!(loaded.entries[0].rule_id, "KZN-SRC-001");
    assert_eq!(loaded.entries[0].first_seen, "2026-01-01");
}

#[test]
fn baseline_save_is_deterministic() {
    let tmp = TempDir::new().unwrap();
    let mut b = Baseline::default();
    b.entries.push(repoctl::model::BaselineEntry {
        rule_id: "KZN-STR-001".to_string(),
        fingerprint: "zzz".to_string(),
        path: "a.txt".to_string(),
        severity: Severity::Low,
        message: "accidental".to_string(),
        first_seen: "2026-01-01".to_string(),
    });
    b.entries.push(repoctl::model::BaselineEntry {
        rule_id: "KZN-STR-001".to_string(),
        fingerprint: "aaa".to_string(),
        path: "b.txt".to_string(),
        severity: Severity::Low,
        message: "accidental".to_string(),
        first_seen: "2026-01-01".to_string(),
    });
    baseline::save(tmp.path(), &b).unwrap();
    let content = std::fs::read_to_string(tmp.path().join(".repoctl/baseline.json")).unwrap();
    // "aaa" fingerprint should sort before "zzz"
    assert!(content.find("\"aaa\"").unwrap() < content.find("\"zzz\"").unwrap());
}

#[test]
fn baseline_diff_classifies_new_retained_fixed() {
    let old = Baseline {
        version: 1,
        generated_by: "repoctl".to_string(),
        entries: vec![
            repoctl::model::BaselineEntry {
                rule_id: "KZN-STR-001".to_string(),
                fingerprint: "fp-old".to_string(),
                path: "old.txt".to_string(),
                severity: Severity::Medium,
                message: "old violation".to_string(),
                first_seen: "2026-01-01".to_string(),
            },
            repoctl::model::BaselineEntry {
                rule_id: "KZN-STR-001".to_string(),
                fingerprint: "fp-retained".to_string(),
                path: "retained.txt".to_string(),
                severity: Severity::Medium,
                message: "still here".to_string(),
                first_seen: "2026-01-01".to_string(),
            },
        ],
    };
    let current = vec![
        Finding {
            rule_id: "KZN-STR-001".to_string(),
            category: repoctl::model::RuleCategory::Structure,
            severity: Severity::Medium,
            path: "new.txt".to_string(),
            line: None,
            message: "brand new".to_string(),
            rationale: String::new(),
            remediation: String::new(),
            fingerprint: repoctl::model::make_fingerprint("KZN-STR-001", "new.txt", "brand new"),
            baseline_status: repoctl::model::BaselineStatus::New,
            language: None,
            file_class: None,
            baseline_eligible: true,
            exception: None,
        },
        Finding {
            rule_id: "KZN-STR-001".to_string(),
            category: repoctl::model::RuleCategory::Structure,
            severity: Severity::Medium,
            path: "retained.txt".to_string(),
            line: None,
            message: "still here".to_string(),
            rationale: String::new(),
            remediation: String::new(),
            fingerprint: "fp-retained".to_string(),
            baseline_status: repoctl::model::BaselineStatus::Baseline,
            language: None,
            file_class: None,
            baseline_eligible: true,
            exception: None,
        },
    ];
    let diff = baseline::diff(&old, &current);
    assert_eq!(diff.new.len(), 1, "should have 1 new finding");
    assert_eq!(diff.new[0].path, "new.txt");
    assert_eq!(diff.fixed.len(), 1, "should have 1 fixed finding");
    assert_eq!(diff.fixed[0].path, "old.txt");
    assert_eq!(diff.retained, 1, "should have 1 retained finding");
}

#[test]
fn baseline_refresh_preserves_first_seen() {
    let tmp = TempDir::new().unwrap();
    write_baseline(
        &tmp,
        r#"{"version":1,"generated_by":"repoctl","entries":[{"rule_id":"KZN-STR-001","fingerprint":"fp-keep","path":"keep.txt","severity":"medium","message":"kept","first_seen":"2025-06-01"}]}"#,
    );
    let current = vec![Finding {
        rule_id: "KZN-STR-001".to_string(),
        category: repoctl::model::RuleCategory::Structure,
        severity: Severity::Medium,
        path: "keep.txt".to_string(),
        line: None,
        message: "kept".to_string(),
        rationale: String::new(),
        remediation: String::new(),
        fingerprint: "fp-keep".to_string(),
        baseline_status: repoctl::model::BaselineStatus::Baseline,
        language: None,
        file_class: None,
        baseline_eligible: true,
        exception: None,
    }];
    let refreshed = baseline::refresh(tmp.path(), &current).unwrap();
    assert_eq!(refreshed.entries.len(), 1);
    assert_eq!(refreshed.entries[0].first_seen, "2025-06-01");
}

#[test]
fn baseline_fingerprint_normalizes_path_separators() {
    let fp1 = repoctl::model::make_fingerprint("KZN-STR-001", "src\\main.rs", "file too long");
    let fp2 = repoctl::model::make_fingerprint("KZN-STR-001", "src/main.rs", "file too long");
    assert_eq!(fp1, fp2, "fingerprint must normalize backslashes");
}

#[test]
fn baseline_fingerprint_normalizes_whitespace() {
    let fp1 = repoctl::model::make_fingerprint(
        "KZN-STR-001",
        "src/main.rs",
        "file  has   extra   spaces",
    );
    let fp2 =
        repoctl::model::make_fingerprint("KZN-STR-001", "src/main.rs", "file has extra spaces");
    assert_eq!(fp1, fp2, "fingerprint must normalize whitespace");
}

#[test]
fn baseline_fingerprint_is_stable() {
    let fp1 = repoctl::model::make_fingerprint("KZN-STR-001", "src/main.rs", "file too long");
    let fp2 = repoctl::model::make_fingerprint("KZN-STR-001", "src/main.rs", "file too long");
    assert_eq!(fp1, fp2);
    assert_ne!(
        fp1,
        repoctl::model::make_fingerprint("KZN-STR-001", "src/other.rs", "file too long")
    );
}
