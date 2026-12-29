//! Integration tests for agent context packets, validation, and output rendering.

mod reports;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use repoctl::agent::context::{build, render_markdown};
use repoctl::agent::report::validate;
use repoctl::config::schema::{Config, Policies};
use repoctl::error::{Diagnostic, ErrorClass, Severity};
use repoctl::model::{
    AgentContext, BaselineStatus, FileCounts, GitChange, GitDiffReport, KaizenReport, Language,
    LanguageDetection, Package, Project, RunReport, RunStatus, RunSummary, TaskKind, TaskResult,
    TaskStatus, ToolStatus,
};

pub fn tool(name: &str, command: &str, available: bool, required: bool) -> ToolStatus {
    ToolStatus {
        name: name.to_string(),
        command: command.to_string(),
        version: available.then(|| format!("{command} 1.0")),
        available,
        required,
        purpose: format!("{name} checks"),
        install_hint: (!available).then(|| format!("install {command}")),
    }
}

pub fn sample_project() -> Project {
    Project {
        root: PathBuf::from("/repo"),
        name: "repoctl".to_string(),
        languages: vec![
            LanguageDetection {
                language: Language::Rust,
                confidence: 0.95,
                evidence: vec![],
                file_count: 12,
                manifest_paths: vec!["Cargo.toml".to_string()],
            },
            LanguageDetection {
                language: Language::Python,
                confidence: 0.8,
                evidence: vec![],
                file_count: 4,
                manifest_paths: vec!["pyproject.toml".to_string()],
            },
        ],
        packages: vec![
            Package {
                root: ".".to_string(),
                name: "repoctl".to_string(),
                language: Language::Rust,
                manifest: "Cargo.toml".to_string(),
                lockfile: Some("Cargo.lock".to_string()),
                package_manager: Some("cargo".to_string()),
                toolchain: None,
                source_roots: vec!["src".to_string()],
                test_roots: vec!["tests".to_string()],
                dependencies: vec![],
                workspace: None,
            },
            Package {
                root: "scripts".to_string(),
                name: "scripts".to_string(),
                language: Language::Python,
                manifest: "scripts/pyproject.toml".to_string(),
                lockfile: None,
                package_manager: None,
                toolchain: None,
                source_roots: vec!["scripts".to_string()],
                test_roots: vec![],
                dependencies: vec![],
                workspace: None,
            },
        ],
        workspaces: vec![],
        files: vec![],
        counts: FileCounts::default(),
        excluded: vec![".git".to_string()],
    }
}

pub fn sample_git() -> GitDiffReport {
    GitDiffReport {
        branch: Some("main".to_string()),
        head: Some("abc1234".to_string()),
        clean_tree: false,
        staged: vec![GitChange {
            path: "src/app.rs".to_string(),
            status: "M ".to_string(),
            staged: true,
            added: 4,
            deleted: 1,
        }],
        unstaged: vec![GitChange {
            path: "docs/ownership.yaml".to_string(),
            status: " M".to_string(),
            staged: false,
            added: 1,
            deleted: 0,
        }],
        untracked: vec!["docs/new file.md".to_string()],
        commit_message: None,
        message_valid: None,
        message_errors: vec![],
    }
}

pub fn sample_context() -> AgentContext {
    let root = PathBuf::from("/repo");
    let config = Config::default();
    let policies = Policies::default();
    let statuses = vec![tool("rustfmt", "rustfmt", true, true)];
    build(
        &root,
        &sample_project(),
        &config,
        &policies,
        &statuses,
        &sample_git(),
    )
}

pub fn sample_run(status: RunStatus) -> RunReport {
    RunReport {
        command: "check".to_string(),
        project_root: ".".to_string(),
        started_at: "2026-01-01T00:00:00Z".to_string(),
        duration_ms: 42,
        status,
        tasks: vec![
            TaskResult {
                task_id: "fmt".to_string(),
                label: "rustfmt check".to_string(),
                kind: TaskKind::FormatCheck,
                status: TaskStatus::Passed,
                exit_code: Some(0),
                stdout: "formatted ok".to_string(),
                stderr: String::new(),
                duration_ms: 10,
                tool_version: Some("rustfmt 1.0".to_string()),
                command: Some(vec![
                    "cargo".to_string(),
                    "fmt".to_string(),
                    "--check".to_string(),
                ]),
                diagnostics: vec![],
            },
            TaskResult {
                task_id: "opt".to_string(),
                label: "optional secret scan".to_string(),
                kind: TaskKind::SecretScan,
                status: TaskStatus::Skipped,
                exit_code: None,
                stdout: String::new(),
                stderr: String::new(),
                duration_ms: 0,
                tool_version: None,
                command: None,
                diagnostics: vec![Diagnostic::config("optional scanner missing")],
            },
        ],
        diagnostics: vec![],
        summary: RunSummary {
            passed: 1,
            failed: 0,
            skipped: 1,
            cancelled: 0,
        },
    }
}

pub fn sample_kaizen(passed: bool) -> KaizenReport {
    KaizenReport {
        findings: vec![],
        baseline_count: 1,
        new_violations: 0,
        fixed_violations: 0,
        stale_baseline_entries: 0,
        expired_exceptions: 0,
        passed,
        rules_evaluated: vec!["KZN001".to_string()],
    }
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn context_packet_is_complete_and_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, ".repoctl/config.yaml", "version: 1\n");
    write(root, ".repoctl/policies.yaml", "version: 1\n");
    write(
        root,
        "docs/ownership.yaml",
        "ownership:\n  src/core: core-team\n  docs: docs-team\n",
    );
    let mut invariants = String::new();
    for i in 0..20 {
        invariants.push_str(&format!("- invariant number {i}\n"));
    }
    write(root, "docs/invariants.md", &invariants);

    let config = Config::default();
    let policies = Policies::default();
    let statuses = vec![
        tool("rustfmt", "rustfmt", true, true),
        tool("pyright", "pyright", false, true),
        tool("ruff", "ruff", false, false),
    ];
    let ctx = build(
        root,
        &sample_project(),
        &config,
        &policies,
        &statuses,
        &sample_git(),
    );

    assert_eq!(ctx.project_name, "repoctl");
    assert_eq!(ctx.root, root.to_string_lossy().replace('\\', "/"));
    assert_eq!(ctx.languages, vec!["python", "rust"]);
    assert_eq!(ctx.packages.len(), 2);
    assert!(ctx.packages.iter().any(|p| p.contains("repoctl")));
    assert!(ctx
        .config_paths
        .contains(&".repoctl/config.yaml".to_string()));
    assert!(ctx
        .config_paths
        .contains(&".repoctl/policies.yaml".to_string()));
    assert_eq!(
        ctx.ownership_summary.get("src/core").map(String::as_str),
        Some("core-team")
    );
    assert_eq!(ctx.invariants.len(), 12);
    assert_eq!(ctx.invariants[0], "invariant number 0");
    assert_eq!(
        ctx.commands,
        vec![
            "repoctl agent",
            "repoctl check",
            "repoctl test",
            "repoctl verify",
            "repoctl commit-gate",
            "repoctl kaizen",
            "repoctl release"
        ]
    );
    assert_eq!(ctx.missing_tools, vec!["pyright"]);
    assert!(ctx.git_status.contains("branch: main"));
    assert!(ctx.git_status.contains("staged: 1"));
    assert!(ctx.git_status.contains("unstaged: 1"));
    assert!(ctx.git_status.contains("untracked: 1"));
    assert_eq!(
        ctx.changed_paths,
        vec!["docs/new file.md", "docs/ownership.yaml", "src/app.rs"]
    );
    assert!(ctx
        .recommended_checks
        .contains(&"repoctl check".to_string()));
    assert!(ctx
        .recommended_checks
        .contains(&"repoctl test --changed".to_string()));
    assert!(ctx
        .recommended_checks
        .contains(&"cargo fmt --check".to_string()));
    assert!(ctx
        .recommended_checks
        .contains(&"repoctl verify".to_string()));
    assert!(ctx
        .agent_rules
        .iter()
        .any(|r| r.contains("policies.yaml") && r.contains("baseline.json")));
    assert!(ctx.agent_rules.iter().any(|r| r.contains("skipped checks")));

    let again = build(
        root,
        &sample_project(),
        &config,
        &policies,
        &statuses,
        &sample_git(),
    );
    assert_eq!(
        serde_json::to_value(&ctx).unwrap(),
        serde_json::to_value(&again).unwrap()
    );
}

#[test]
fn context_strips_opaque_invariant_tags_and_joins_wrapped_lines() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "docs/invariants.md",
        "# Invariants\n\n\
         - `[INV-001] forbid shell execution`: `Command::new(\"sh\")` is prohibited\n  in `src/**`. Use argument arrays directly.\n\
         - [INV-002] require manifest\n",
    );
    let ctx = build(
        dir.path(),
        &sample_project(),
        &Config::default(),
        &Policies::default(),
        &[],
        &GitDiffReport::default(),
    );
    assert_eq!(
        ctx.invariants,
        vec![
            "forbid shell execution: `Command::new(\"sh\")` is prohibited in `src/**`. Use argument arrays directly.",
            "require manifest"
        ]
    );
    let rendered = render_markdown(&ctx);
    assert!(!rendered.contains("INV-"), "{rendered}");
}

#[test]
fn context_parses_list_style_ownership_and_bullet_invariants() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "docs/ownership.yaml",
        "- path: src/api\n  owner: api-team\n- path: src/db\n  team: data-team\n",
    );
    write(
        dir.path(),
        "docs/invariants.md",
        "# Invariants\n\n* No direct DB access from API\n- All public APIs documented\nplain text ignored\n",
    );
    let ctx = build(
        dir.path(),
        &sample_project(),
        &Config::default(),
        &Policies::default(),
        &[],
        &GitDiffReport::default(),
    );
    let mut expected = BTreeMap::new();
    expected.insert("src/api".to_string(), "api-team".to_string());
    expected.insert("src/db".to_string(), "data-team".to_string());
    assert_eq!(ctx.ownership_summary, expected);
    assert_eq!(
        ctx.invariants,
        vec!["No direct DB access from API", "All public APIs documented"]
    );
    assert_eq!(
        ctx.git_status,
        "branch: detached; staged: 0, unstaged: 0, untracked: 0; clean"
    );
    assert!(ctx.recommended_checks.contains(&"repoctl test".to_string()));
    assert!(!ctx
        .recommended_checks
        .contains(&"repoctl verify".to_string()));
}

#[test]
fn render_markdown_contains_concise_sections() {
    let ctx = sample_context();
    let md = render_markdown(&ctx);
    for header in [
        "# Agent Context: repoctl",
        "## Languages & Packages",
        "## Configuration & Ownership",
        "## Commands",
        "## Missing Required Tools",
        "## Git Status",
        "## Recommended Checks",
        "## Agent Rules",
    ] {
        assert!(md.contains(header), "missing header {header}");
    }
    assert!(md.contains("docs/new file.md"));
    assert!(md.contains("repoctl commit-gate"));
    assert!(md.lines().count() < 80, "packet must stay compact");
}

#[test]
fn validation_catches_policy_and_baseline_changes() {
    let root = Path::new("/repo");
    for protected in [".repoctl/policies.yaml", "./.repoctl/baseline.json"] {
        let report = validate(
            root,
            &sample_run(RunStatus::Passed),
            &sample_kaizen(true),
            &[protected.to_string(), "src/app.rs".to_string()],
        );
        assert!(!report.valid, "protected path {protected} must fail");
        let check = report
            .checks
            .iter()
            .find(|c| c.name == "policy_baseline_protection")
            .unwrap();
        assert!(!check.passed);
        assert!(check.detail.contains("human review"));
    }
    let clean = validate(
        root,
        &sample_run(RunStatus::Passed),
        &sample_kaizen(true),
        &["src/app.rs".to_string()],
    );
    assert!(clean.valid);
    assert!(
        clean
            .checks
            .iter()
            .find(|c| c.name == "policy_baseline_protection")
            .unwrap()
            .passed
    );
}

#[test]
fn validation_catches_failing_run_and_critical_missing_tools() {
    let root = Path::new("/repo");
    let failing = validate(
        root,
        &sample_run(RunStatus::Failed),
        &sample_kaizen(true),
        &[],
    );
    assert!(!failing.valid);
    assert!(
        !failing
            .checks
            .iter()
            .find(|c| c.name == "run_status")
            .unwrap()
            .passed
    );

    let mut run = sample_run(RunStatus::Passed);
    run.diagnostics.push(Diagnostic {
        class: ErrorClass::MissingTool,
        severity: Severity::Critical,
        message: "required tool missing".to_string(),
        path: None,
        line: None,
        rationale: None,
        remediation: Some("install cargo".to_string()),
        baseline_status: None,
        skipped: false,
        tool: Some("cargo".to_string()),
    });
    let missing = validate(root, &run, &sample_kaizen(true), &[]);
    assert!(!missing.valid);
    let check = missing
        .checks
        .iter()
        .find(|c| c.name == "run_status")
        .unwrap();
    assert!(!check.passed);
    assert!(check.detail.contains("cargo"), "{}", check.detail);
}

#[test]
fn validation_catches_failing_kaizen_and_lists_skipped_tasks() {
    let root = Path::new("/repo");
    let report = validate(
        root,
        &sample_run(RunStatus::Passed),
        &sample_kaizen(false),
        &[],
    );
    assert!(!report.valid);
    assert!(
        !report
            .checks
            .iter()
            .find(|c| c.name == "kaizen_ratchet")
            .unwrap()
            .passed
    );
    assert_eq!(report.skipped.len(), 1);
    assert!(report.skipped[0].contains("optional secret scan"));
    assert!(report.skipped[0].contains("optional scanner missing"));

    let baseline_only = KaizenReport {
        findings: vec![repoctl::model::Finding::new(
            "KZN001",
            repoctl::model::RuleCategory::Structure,
            Severity::Low,
            "docs/old.md",
            "known finding",
        )],
        baseline_count: 1,
        new_violations: 0,
        fixed_violations: 0,
        stale_baseline_entries: 0,
        expired_exceptions: 0,
        passed: true,
        rules_evaluated: vec![],
    };
    let mut baseline = baseline_only.findings[0].clone();
    baseline.baseline_status = BaselineStatus::Baseline;
    let mut with_baseline = baseline_only;
    with_baseline.findings = vec![baseline];
    let valid = validate(root, &sample_run(RunStatus::Passed), &with_baseline, &[]);
    assert!(valid.valid);
}
