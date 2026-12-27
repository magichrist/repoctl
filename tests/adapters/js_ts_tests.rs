use std::fs;

use repoctl::adapters::{javascript, typescript};
use repoctl::config::schema::{Config, ToolSelection};
use repoctl::model::{Language, Requirement, TaskKind};

use crate::common::{find_task, find_tool, fixture, package, project};

#[test]
fn javascript_default_capabilities_and_unavailable_typecheck() {
    let root = fixture("javascript");
    let mut pkg = package(".", Language::JavaScript);
    pkg.manifest = "package.json".to_string();
    pkg.lockfile = Some("pnpm-lock.yaml".to_string());
    pkg.package_manager = Some("pnpm".to_string());
    pkg.source_roots = vec!["src".to_string()];
    pkg.dependencies = vec!["vitest".to_string()];
    let project = project(root, &[Language::JavaScript], vec![pkg]);
    let config = Config::default();

    let tasks = javascript::tasks(&project, &config);
    let tools = javascript::tools(&project, &config);

    assert_eq!(
        find_task(&tasks, "javascript:.:format-check")
            .command
            .as_deref()
            .unwrap(),
        &["prettier", "--check", "src"]
    );
    assert_eq!(
        find_task(&tasks, "javascript:.:lint")
            .command
            .as_deref()
            .unwrap(),
        &["eslint", "src"]
    );
    let typecheck = find_task(&tasks, "javascript:.:typecheck");
    assert_eq!(typecheck.kind, TaskKind::Typecheck);
    assert_eq!(typecheck.requirement, Requirement::Unavailable);
    assert_eq!(typecheck.command, None);
    assert!(typecheck
        .skipped_reason
        .as_deref()
        .unwrap()
        .to_lowercase()
        .contains("unavailable"));

    let test = find_task(&tasks, "javascript:.:test");
    assert_eq!(test.command.as_deref().unwrap(), &["vitest", "run"]);
    assert_eq!(test.language, Some(Language::JavaScript));
    assert_eq!(
        find_task(&tasks, "javascript:.:dependency-audit")
            .command
            .as_deref()
            .unwrap(),
        &["pnpm", "audit"]
    );
    assert_eq!(
        find_tool(&tools, "pnpm-audit").requirement,
        Requirement::Optional
    );
    assert!(!tasks.iter().any(|t| t
        .command
        .as_ref()
        .is_some_and(|argv| argv.iter().any(|arg| arg == "npx"))));
}

#[test]
fn javascript_prefers_local_vitest_binary_when_present() {
    let root = tempfile::tempdir().expect("tempdir");
    fs::copy(
        fixture("javascript/package.json"),
        root.path().join("package.json"),
    )
    .unwrap();
    let bin_dir = root.path().join("node_modules/.bin");
    fs::create_dir_all(&bin_dir).unwrap();
    fs::write(bin_dir.join("vitest"), "#!/bin/sh\nexit 0\n").unwrap();

    let project = project(
        root.path().to_path_buf(),
        &[Language::JavaScript],
        vec![package(".", Language::JavaScript)],
    );
    let tasks = javascript::tasks(&project, &Config::default());
    assert_eq!(
        find_task(&tasks, "javascript:.:test")
            .command
            .as_deref()
            .unwrap(),
        &["./node_modules/.bin/vitest", "run"]
    );
}

#[test]
fn javascript_dependency_audit_follows_lockfile_and_override() {
    let root = tempfile::tempdir().expect("tempdir");
    let config = Config::default();

    for (name, lockfile, expected) in [
        (
            "npm",
            "package-lock.json",
            vec!["npm", "audit", "--audit-level=high"],
        ),
        ("pnpm", "pnpm-lock.yaml", vec!["pnpm", "audit"]),
        ("yarn", "yarn.lock", vec!["yarn", "audit"]),
        ("bun", "bun.lockb", vec!["bun", "audit"]),
    ] {
        let mut pkg = package(".", Language::JavaScript);
        pkg.lockfile = Some(lockfile.to_string());
        let proj = project(
            root.path().to_path_buf(),
            &[Language::JavaScript],
            vec![pkg],
        );
        let tasks = javascript::tasks(&proj, &config);
        assert_eq!(
            find_task(&tasks, "javascript:.:dependency-audit")
                .command
                .as_deref()
                .unwrap(),
            expected,
            "lockfile {name}"
        );
    }

    let mut cfg = Config::default();
    cfg.tools.javascript = ToolSelection(
        [("dependency_audit".into(), "yarn-audit".into())]
            .into_iter()
            .collect(),
    );
    let mut pkg = package(".", Language::JavaScript);
    pkg.lockfile = Some("package-lock.json".to_string());
    let proj = project(
        root.path().to_path_buf(),
        &[Language::JavaScript],
        vec![pkg],
    );
    assert_eq!(
        find_task(
            &javascript::tasks(&proj, &cfg),
            "javascript:.:dependency-audit"
        )
        .command
        .as_deref()
        .unwrap(),
        &["yarn", "audit"]
    );
}

#[test]
fn typescript_typecheck_uses_no_emit_and_tsconfig() {
    let root = fixture("typescript");
    let mut pkg = package(".", Language::TypeScript);
    pkg.manifest = "package.json".to_string();
    let project = project(root, &[Language::TypeScript], vec![pkg]);
    let config = Config::default();

    let tasks = typescript::tasks(&project, &config);
    let typecheck = find_task(&tasks, "typescript:.:typecheck");
    assert_eq!(typecheck.kind, TaskKind::Typecheck);
    assert_eq!(typecheck.requirement, Requirement::Required);
    assert_eq!(
        typecheck.command.as_deref().unwrap(),
        &["tsc", "--noEmit", "-p", "tsconfig.json"]
    );
    assert_eq!(typecheck.language, Some(Language::TypeScript));
    assert_eq!(
        find_task(&tasks, "typescript:.:test")
            .command
            .as_deref()
            .unwrap(),
        &["jest"]
    );
    assert_eq!(
        find_task(&tasks, "typescript:.:format-check")
            .command
            .as_deref()
            .unwrap(),
        &["prettier", "--check", "."]
    );
    assert_eq!(typescript::tasks(&project, &config), tasks);
}

#[test]
fn typescript_without_tsconfig_is_explicitly_unavailable() {
    let root = tempfile::tempdir().expect("tempdir");
    let project = project(
        root.path().to_path_buf(),
        &[Language::TypeScript],
        vec![package(".", Language::TypeScript)],
    );
    let tasks = typescript::tasks(&project, &Config::default());
    let typecheck = find_task(&tasks, "typescript:.:typecheck");
    assert_eq!(typecheck.requirement, Requirement::Unavailable);
    assert_eq!(typecheck.command, None);
    assert!(typecheck
        .skipped_reason
        .as_deref()
        .unwrap()
        .contains("tsconfig.json"));
}

#[test]
fn mixed_javascript_and_typescript_tasks_remain_distinct() {
    let root = fixture("typescript");
    let mut js = package("web", Language::JavaScript);
    js.manifest = "web/package.json".to_string();
    let mut ts = package("app", Language::TypeScript);
    ts.manifest = "package.json".to_string();

    let project = project(
        root,
        &[Language::JavaScript, Language::TypeScript],
        vec![js, ts],
    );
    let tasks = repoctl::adapters::tasks(&project, &Config::default());

    let ids: Vec<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(
        ids.iter()
            .filter(|id| **id == "javascript:web:test")
            .count(),
        1
    );
    assert_eq!(
        ids.iter()
            .filter(|id| **id == "typescript:app:test")
            .count(),
        1
    );
    assert_eq!(
        ids.iter()
            .filter(|id| **id == "typescript:app:typecheck")
            .count(),
        1
    );
    assert!(!ids.contains(&"javascript:app:typecheck"));
    assert!(!ids.contains(&"typescript:web:typecheck"));

    assert_eq!(
        find_task(&tasks, "typescript:app:typecheck")
            .command
            .as_deref()
            .unwrap(),
        &["tsc", "--noEmit", "-p", "../tsconfig.json"]
    );
    assert_eq!(
        find_task(&tasks, "javascript:web:typecheck").requirement,
        Requirement::Unavailable
    );
}

#[test]
fn javascript_unknown_formatter_reports_unavailable_reason() {
    let root = fixture("javascript");
    let project = project(
        root,
        &[Language::JavaScript],
        vec![package(".", Language::JavaScript)],
    );
    let mut config = Config::default();
    config.tools.javascript = ToolSelection(
        [("formatter".into(), "mystery-fmt".into())]
            .into_iter()
            .collect(),
    );
    let tasks = javascript::tasks(&project, &config);
    let fmt = find_task(&tasks, "javascript:.:format-check");
    assert_eq!(fmt.requirement, Requirement::Unavailable);
    assert!(fmt
        .skipped_reason
        .as_deref()
        .unwrap()
        .contains("mystery-fmt"));
}
