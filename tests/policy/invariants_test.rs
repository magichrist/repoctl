use std::fs;

use repoctl::config::schema::{Config, Policies};
use repoctl::model::Project;
use repoctl::policy::invariants;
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
fn invariants_enforced_forbid_pattern() {
    let tmp = TempDir::new().unwrap();
    write_file(
        &tmp,
        "docs/invariants.md",
        "# Invariants\n- [INV-001] forbid `sh` in `src/**`\n",
    );
    write_file(
        &tmp,
        "src/main.rs",
        "use std::process::Command;\nfn main() { Command::new(\"sh\"); }\n",
    );

    let config = empty_config();
    let mut policies = Policies::default();
    policies.invariants.enforce = true;
    policies.invariants.file = "docs/invariants.md".to_string();

    let project = empty_project();
    let findings = invariants::check(tmp.path(), &project, &config, &policies, None);

    let inv: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-INV-001")
        .collect();
    assert!(!inv.is_empty(), "should detect forbidden sh usage");
}

#[test]
fn invariants_require_path() {
    let tmp = TempDir::new().unwrap();
    write_file(
        &tmp,
        "docs/invariants.md",
        "# Invariants\n- [INV-003] require `Cargo.toml`\n",
    );
    // Cargo.toml missing

    let config = empty_config();
    let mut policies = Policies::default();
    policies.invariants.enforce = true;
    policies.invariants.file = "docs/invariants.md".to_string();

    let project = empty_project();
    let findings = invariants::check(tmp.path(), &project, &config, &policies, None);

    let inv: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-INV-003")
        .collect();
    assert!(!inv.is_empty(), "should detect missing required path");
}

#[test]
fn invariants_require_path_present_passes() {
    let tmp = TempDir::new().unwrap();
    write_file(
        &tmp,
        "docs/invariants.md",
        "# Invariants\n- [INV-003] require `Cargo.toml`\n",
    );
    write_file(&tmp, "Cargo.toml", "[package]\n");

    let config = empty_config();
    let mut policies = Policies::default();
    policies.invariants.enforce = true;
    policies.invariants.file = "docs/invariants.md".to_string();

    let project = empty_project();
    let findings = invariants::check(tmp.path(), &project, &config, &policies, None);

    let inv: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-INV-003")
        .collect();
    assert!(inv.is_empty(), "present required path should pass");
}

#[test]
fn invariants_must_not_match_glob_pattern() {
    let tmp = TempDir::new().unwrap();
    write_file(
        &tmp,
        "docs/invariants.md",
        "# Invariants\n- [INV-004] `*.env` must not match `SECRET=`\n",
    );
    write_file(&tmp, "config/.env", "SECRET=abc123\n");

    let config = empty_config();
    let mut policies = Policies::default();
    policies.invariants.enforce = true;
    policies.invariants.file = "docs/invariants.md".to_string();

    let project = empty_project();
    let findings = invariants::check(tmp.path(), &project, &config, &policies, None);

    let inv: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-INV-004")
        .collect();
    assert!(!inv.is_empty(), "should detect must-not-match violation");
}

#[test]
fn invariants_unknown_lines_ignored_safely() {
    let tmp = TempDir::new().unwrap();
    write_file(
        &tmp,
        "docs/invariants.md",
        "# Invariants\n- This is just a comment, not an executable rule\n- [INV-999] some random unparseable statement here\n",
    );
    write_file(&tmp, "src/main.rs", "fn main() {}\n");

    let config = empty_config();
    let mut policies = Policies::default();
    policies.invariants.enforce = true;
    policies.invariants.file = "docs/invariants.md".to_string();

    let project = empty_project();
    let findings = invariants::check(tmp.path(), &project, &config, &policies, None);

    // Should not produce any invariant findings for unparseable lines
    let inv: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id.starts_with("KZN-INV-"))
        .collect();
    assert!(inv.is_empty(), "unknown lines should be ignored safely");
}

#[test]
fn invariants_disabled_returns_empty() {
    let tmp = TempDir::new().unwrap();
    write_file(
        &tmp,
        "docs/invariants.md",
        "# Invariants\n- [INV-001] forbid `sh` in `src/**`\n",
    );

    let config = empty_config();
    let mut policies = Policies::default();
    policies.invariants.enforce = false;

    let project = empty_project();
    let findings = invariants::check(tmp.path(), &project, &config, &policies, None);

    assert!(
        findings.is_empty(),
        "disabled invariants should return empty"
    );
}

#[test]
fn invariants_missing_file_returns_empty() {
    let tmp = TempDir::new().unwrap();
    // No invariants.md

    let config = empty_config();
    let mut policies = Policies::default();
    policies.invariants.enforce = true;
    policies.invariants.file = "docs/invariants.md".to_string();

    let project = empty_project();
    let findings = invariants::check(tmp.path(), &project, &config, &policies, None);

    assert!(
        findings.is_empty(),
        "missing invariants file should return empty"
    );
}

#[test]
fn invariants_plain_markdown_must_not_quoted() {
    let tmp = TempDir::new().unwrap();
    write_file(
        &tmp,
        "docs/invariants.md",
        "# Invariants\n- must not contain `debugger;` in source\n",
    );
    write_file(&tmp, "src/app.js", "debugger;\nconsole.log('hi');\n");

    let config = empty_config();
    let mut policies = Policies::default();
    policies.invariants.enforce = true;
    policies.invariants.file = "docs/invariants.md".to_string();

    let project = empty_project();
    let findings = invariants::check(tmp.path(), &project, &config, &policies, None);

    let inv: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-INV-000")
        .collect();
    assert!(
        !inv.is_empty(),
        "should detect plain markdown must-not-contain"
    );
}
