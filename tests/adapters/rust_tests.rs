use repoctl::adapters::rust;
use repoctl::config::schema::{Config, ToolSelection};
use repoctl::model::{Language, Requirement, TaskKind};

use crate::common::{find_task, find_tool, fixture, package, project};

#[test]
fn rust_default_commands_are_non_mutating_and_complete() {
    let root = fixture("rust");
    let project = project(root, &[Language::Rust], vec![package(".", Language::Rust)]);
    let config = Config::default();

    let tasks = rust::tasks(&project, &config);
    let tools = rust::tools(&project, &config);

    assert_eq!(
        find_task(&tasks, "rust:.:format-check")
            .command
            .as_deref()
            .unwrap(),
        &["cargo", "fmt", "--check"]
    );
    assert_eq!(
        find_task(&tasks, "rust:.:lint").command.as_deref().unwrap(),
        &[
            "cargo",
            "clippy",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings"
        ]
    );
    assert_eq!(
        find_task(&tasks, "rust:.:typecheck")
            .command
            .as_deref()
            .unwrap(),
        &["cargo", "check", "--all-targets"]
    );
    assert_eq!(
        find_task(&tasks, "rust:.:test").command.as_deref().unwrap(),
        &["cargo", "test", "--all-targets"]
    );
    assert_eq!(
        find_task(&tasks, "rust:.:build")
            .command
            .as_deref()
            .unwrap(),
        &["cargo", "build"]
    );
    assert_eq!(
        find_task(&tasks, "rust:.:dependency-audit")
            .command
            .as_deref()
            .unwrap(),
        &["cargo-audit", "audit"]
    );

    for id in [
        "rust:.:format-check",
        "rust:.:lint",
        "rust:.:typecheck",
        "rust:.:test",
        "rust:.:build",
    ] {
        assert_eq!(
            find_task(&tasks, id).requirement,
            Requirement::Required,
            "{id}"
        );
    }
    assert_eq!(
        find_task(&tasks, "rust:.:dependency-audit").requirement,
        Requirement::Optional
    );

    // Cross-language optional security scanners.
    let secret = find_task(&tasks, "security:.:secret-scan");
    assert_eq!(secret.kind, TaskKind::SecretScan);
    assert_eq!(
        secret.command.as_deref().unwrap(),
        &["gitleaks", "detect", "--no-banner", "--redact"]
    );
    assert_eq!(secret.requirement, Requirement::Optional);
    assert_eq!(secret.language, None);
    let static_analysis = find_task(&tasks, "security:.:static-analysis");
    assert_eq!(static_analysis.kind, TaskKind::StaticAnalysis);
    assert_eq!(
        static_analysis.command.as_deref().unwrap(),
        &["semgrep", "scan", "--error", "--quiet"]
    );
    assert_eq!(static_analysis.requirement, Requirement::Optional);

    assert_eq!(find_tool(&tools, "cargo-fmt").command, "cargo");
    assert_eq!(
        find_tool(&tools, "gitleaks").requirement,
        Requirement::Optional
    );
    assert_eq!(rust::tasks(&project, &config), tasks);
}

#[test]
fn rust_library_without_tests_still_gets_cargo_test() {
    let root = fixture("rust");
    let project = project(root, &[Language::Rust], vec![package(".", Language::Rust)]);
    let tasks = rust::tasks(&project, &Config::default());
    let test = find_task(&tasks, "rust:.:test");
    assert_eq!(test.kind, TaskKind::UnitTests);
    assert_eq!(
        test.command.as_deref().unwrap(),
        &["cargo", "test", "--all-targets"]
    );
    assert_eq!(test.requirement, Requirement::Required);
}

#[test]
fn rust_config_overrides_and_unknown_tool_handling() {
    let root = fixture("rust");
    let project = project(root, &[Language::Rust], vec![package(".", Language::Rust)]);
    let mut config = Config::default();
    config.tools.rust = ToolSelection(
        [
            ("formatter".into(), "cargo-fmt".into()),
            ("linter".into(), "clippy".into()),
            ("typechecker".into(), "cargo-check".into()),
            ("tester".into(), "nextest".into()),
            ("dependency_audit".into(), "cargo-deny".into()),
            ("security".into(), "gitleaks".into()),
        ]
        .into_iter()
        .collect(),
    );
    let tasks = rust::tasks(&project, &config);
    assert_eq!(
        find_task(&tasks, "rust:.:test").command.as_deref().unwrap(),
        &["cargo", "nextest", "run", "--all-targets"]
    );
    assert_eq!(
        find_task(&tasks, "rust:.:dependency-audit")
            .command
            .as_deref()
            .unwrap(),
        &["cargo-deny", "deny", "check", "advisories"]
    );
    assert_eq!(
        find_task(&tasks, "rust:.:security-audit")
            .command
            .as_deref()
            .unwrap(),
        &["gitleaks", "detect", "--no-banner", "--redact"]
    );

    let mut bad = Config::default();
    bad.tools.rust = ToolSelection(
        [("linter".into(), "nonexistent-linter".into())]
            .into_iter()
            .collect(),
    );
    let tasks = rust::tasks(&project, &bad);
    let lint = find_task(&tasks, "rust:.:lint");
    assert_eq!(lint.requirement, Requirement::Unavailable);
    assert_eq!(lint.command, None);
    assert!(lint
        .skipped_reason
        .as_deref()
        .unwrap()
        .contains("nonexistent-linter"));
}
