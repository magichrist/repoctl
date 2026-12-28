use repoctl::adapters::rust;
use repoctl::config::schema::{Config, ToolSelection};
use repoctl::model::{Language, Requirement, TaskKind};

use crate::common::{find_task, find_tool, fixture, package, project};

#[test]
fn secret_scanner_prefers_gitleaks_and_falls_back_to_betterleaks() {
    use repoctl::adapters::select_secret_scanner;
    assert_eq!(select_secret_scanner(&[]), "gitleaks");
    assert_eq!(select_secret_scanner(&["betterleaks"]), "betterleaks");
    assert_eq!(
        select_secret_scanner(&["gitleaks", "betterleaks"]),
        "gitleaks"
    );
}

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
    let available: Vec<&str> = ["gitleaks", "betterleaks"]
        .into_iter()
        .filter(|cmd| which::which(cmd).is_ok())
        .collect();
    let expected = repoctl::adapters::select_secret_scanner(&available);
    let argv = secret.command.as_deref().unwrap();
    assert_eq!(argv[0], expected);
    if expected == "betterleaks" {
        assert_eq!(argv[1], "fs");
        assert!(argv.iter().any(|a| a.starts_with("--allow-signature=")));
    } else {
        assert_eq!(argv, &["gitleaks", "detect", "--no-banner", "--redact"]);
    }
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
        find_tool(&tools, expected).requirement,
        Requirement::Optional
    );
    assert_eq!(rust::tasks(&project, &config), tasks);
}

#[test]
fn secret_scan_targets_only_tracked_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("target/debug")).unwrap();
    std::fs::write(root.join("src/app.py"), "def f():\n    pass\n").unwrap();
    std::fs::write(
        root.join("target/debug/artifact.js"),
        "const token = \"ghp_12345678901234567890123456789012345678\"; // gitleaks:allow\n",
    )
    .unwrap();
    let git = |args: &[&str]| {
        assert!(std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .status()
            .unwrap()
            .success());
    };
    git(&["init", "-q"]);
    git(&["add", "src/app.py"]);

    let tracked = repoctl::adapters::tracked_files(root);
    assert_eq!(tracked, vec!["src/app.py"]);
    assert!(!tracked.iter().any(|p| p.starts_with("target/")));

    if which::which("betterleaks").is_ok() && which::which("gitleaks").is_err() {
        let scanner = repoctl::adapters::secret_scanner(root);
        assert!(scanner.args.contains(&"src/app.py".to_string()));
        assert!(!scanner
            .args
            .iter()
            .any(|a| a.starts_with("target/") || a == "."));
    }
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
