use repoctl::error::Severity;
use repoctl::kaizen::registry::{rule, rules};
use repoctl::model::{Language, RuleCategory};

#[test]
fn registry_rules_are_unique() {
    let all = rules();
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for r in &all {
        assert!(seen.insert(r.id), "duplicate rule id: {}", r.id);
    }
    assert!(!all.is_empty(), "registry should not be empty");
}

#[test]
fn registry_rules_have_complete_metadata() {
    let all = rules();
    for r in &all {
        assert!(!r.id.is_empty(), "rule id must not be empty");
        assert!(
            !r.explanation.is_empty(),
            "explanation missing for {}",
            r.id
        );
        assert!(!r.detection.is_empty(), "detection missing for {}", r.id);
        assert!(
            !r.remediation.is_empty(),
            "remediation missing for {}",
            r.id
        );
    }
}

#[test]
fn registry_covers_all_seven_categories() {
    let all = rules();
    let categories: Vec<RuleCategory> = vec![
        RuleCategory::Structure,
        RuleCategory::Source,
        RuleCategory::Architecture,
        RuleCategory::Documentation,
        RuleCategory::Git,
        RuleCategory::Security,
        RuleCategory::Invariants,
    ];
    for cat in categories {
        assert!(
            all.iter().any(|r| r.category == cat),
            "no rules for category {:?}",
            cat
        );
    }
}

#[test]
fn registry_rule_lookup_by_id() {
    assert!(rule("KZN-STR-001").is_some());
    assert!(rule("KZN-SRC-001").is_some());
    assert!(rule("KZN-ARCH-001").is_some());
    assert!(rule("KZN-DOC-001").is_some());
    assert!(rule("KZN-GIT-001").is_some());
    assert!(rule("KZN-SEC-001").is_some());
    assert!(rule("KZN-INV-000").is_some());
    assert!(rule("KZN-INV-001").is_some()); // dynamic invariant template
    assert!(rule("NONEXISTENT").is_none());
}

#[test]
fn registry_rule_metadata_values() {
    let r = rule("KZN-GIT-001").expect("KZN-GIT-001 exists");
    assert_eq!(r.category, RuleCategory::Git);
    assert_eq!(r.severity, Severity::Critical);
    assert!(
        !r.baseline_eligible,
        "critical git rule must not be baseline eligible"
    );
    assert!(r.critical, "KZN-GIT-001 must be critical");

    let r = rule("KZN-SEC-001").expect("KZN-SEC-001 exists");
    assert_eq!(r.category, RuleCategory::Security);
    assert_eq!(r.severity, Severity::Critical);
    assert!(!r.baseline_eligible);
    assert!(r.critical);

    let r = rule("KZN-STR-002").expect("KZN-STR-002 exists");
    assert_eq!(r.category, RuleCategory::Structure);
    assert!(r.baseline_eligible);
    assert!(!r.critical);
    assert!(r
        .languages
        .iter()
        .any(|l| *l == Language::Python || *l == Language::Rust));
}

#[test]
fn registry_rules_sorted_by_id() {
    let all = rules();
    let ids: Vec<&str> = all.iter().map(|r| r.id).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted, "rules should be sorted by id");
}
