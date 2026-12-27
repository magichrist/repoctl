use std::fs;

use repoctl::config::schema::{Config, Policies};
use repoctl::model::Project;
use repoctl::policy::architecture;
use tempfile::TempDir;

fn empty_config() -> Config {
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

fn write_file(tmp: &TempDir, rel: &str, content: &str) {
    let path = tmp.path().join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, content).unwrap();
}

#[test]
fn architecture_forbidden_imports_detected() {
    let tmp = TempDir::new().unwrap();
    write_file(
        &tmp,
        "src/bad.rs",
        "use std::net::TcpListener;\nuse forbidden_crate::secret;\n",
    );

    let config = empty_config();
    let mut policies = Policies::default();
    policies.architecture.forbidden_imports =
        vec![("src/**".to_string(), "forbidden_crate".to_string())];

    let project = empty_project();
    let findings = architecture::check(tmp.path(), &project, &config, &policies);

    let forbidden: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-ARCH-001")
        .collect();
    assert!(
        forbidden
            .iter()
            .any(|f| f.message.contains("forbidden_crate")),
        "should detect forbidden import"
    );
}

#[test]
fn architecture_circular_dependency_detected() {
    let tmp = TempDir::new().unwrap();
    // module_a uses module_b, module_b uses module_a
    write_file(&tmp, "packages/a/mod.rs", "use crate::b;\nfn foo() {}\n");
    write_file(&tmp, "packages/b/mod.rs", "use crate::a;\nfn bar() {}\n");

    let config = empty_config();
    let mut policies = Policies::default();
    policies.architecture.reject_circular_dependencies = true;

    let project = empty_project();
    let findings = architecture::check(tmp.path(), &project, &config, &policies);

    let cycles: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-ARCH-002")
        .collect();
    assert!(!cycles.is_empty(), "should detect circular dependency");
}

#[test]
fn architecture_no_cycle_when_acyclic() {
    let tmp = TempDir::new().unwrap();
    write_file(&tmp, "packages/a/mod.rs", "use crate::b;\nfn foo() {}\n");
    write_file(&tmp, "packages/b/mod.rs", "fn bar() {}\n");

    let config = empty_config();
    let mut policies = Policies::default();
    policies.architecture.reject_circular_dependencies = true;

    let project = empty_project();
    let findings = architecture::check(tmp.path(), &project, &config, &policies);

    let cycles: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-ARCH-002")
        .collect();
    assert!(
        cycles.is_empty(),
        "should not detect cycle in acyclic graph"
    );
}

#[test]
fn architecture_ownership_violation_outside_roots() {
    let tmp = TempDir::new().unwrap();
    // Write ownership file
    write_file(
        &tmp,
        "docs/ownership.yaml",
        "owners:\n  - path: src/**\n    owner: cli\n",
    );
    // Source file outside declared root
    write_file(&tmp, "lib/rogue.rs", "fn rogue() {}\n");

    let config = empty_config();
    let mut policies = Policies::default();
    policies.architecture.enforce_boundaries = true;
    policies.architecture.ownership_file = "docs/ownership.yaml".to_string();

    let project = empty_project();
    let findings = architecture::check(tmp.path(), &project, &config, &policies);

    let violations: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-ARCH-003")
        .collect();
    assert!(
        violations.iter().any(|f| f.path == "lib/rogue.rs"),
        "should detect ownership violation"
    );
}

#[test]
fn architecture_no_ownership_violation_when_file_missing() {
    let tmp = TempDir::new().unwrap();
    write_file(&tmp, "lib/rogue.rs", "fn rogue() {}\n");

    let config = empty_config();
    let mut policies = Policies::default();
    policies.architecture.enforce_boundaries = true;
    // No ownership file exists

    let project = empty_project();
    let findings = architecture::check(tmp.path(), &project, &config, &policies);

    let violations: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-ARCH-003")
        .collect();
    assert!(
        violations.is_empty(),
        "no ownership file means no boundary enforcement"
    );
}

#[test]
fn architecture_forbidden_import_no_match_when_not_applicable() {
    let tmp = TempDir::new().unwrap();
    write_file(&tmp, "src/good.rs", "use std::collections::HashMap;\n");

    let config = empty_config();
    let mut policies = Policies::default();
    policies.architecture.forbidden_imports =
        vec![("tests/**".to_string(), "forbidden".to_string())];

    let project = empty_project();
    let findings = architecture::check(tmp.path(), &project, &config, &policies);

    let forbidden: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-ARCH-001")
        .collect();
    assert!(forbidden.is_empty(), "should not flag non-matching glob");
}
