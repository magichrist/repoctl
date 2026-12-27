use repoctl::adapters::python;
use repoctl::config::schema::{Config, ToolSelection};
use repoctl::model::{Language, Requirement, TaskKind};

use crate::common::{find_task, find_tool, fixture, package, project};

#[test]
fn python_default_tools_and_tasks_follow_plan04() {
    let root = fixture("python");
    let project = project(
        root,
        &[Language::Python],
        vec![package(".", Language::Python)],
    );
    let config = Config::default();
    let tools = python::tools(&project, &config);
    let tasks = python::tasks(&project, &config);

    assert_eq!(find_tool(&tools, "ruff").command, "ruff");
    assert_eq!(find_tool(&tools, "pyright").command, "pyright");
    assert_eq!(find_tool(&tools, "pytest").command, "pytest");
    assert_eq!(find_tool(&tools, "bandit").command, "bandit");
    assert_eq!(find_tool(&tools, "pip-audit").command, "pip-audit");

    let fmt = find_task(&tasks, "python:.:format-check");
    assert_eq!(fmt.kind, TaskKind::FormatCheck);
    assert_eq!(fmt.language, Some(Language::Python));
    assert_eq!(fmt.cwd.as_deref(), Some("."));
    assert_eq!(fmt.requirement, Requirement::Required);
    assert_eq!(
        fmt.command.as_deref().unwrap(),
        &["ruff", "format", "--check", "."]
    );
    assert!(!fmt
        .command
        .as_deref()
        .unwrap()
        .iter()
        .any(|a| a == "--write" || a == "-w"));
    assert!(!fmt.tool.as_ref().unwrap().install_hint.is_empty());

    assert_eq!(
        find_task(&tasks, "python:.:lint")
            .command
            .as_deref()
            .unwrap(),
        &["ruff", "check", "."]
    );
    assert_eq!(
        find_task(&tasks, "python:.:typecheck")
            .command
            .as_deref()
            .unwrap(),
        &["pyright", "."]
    );
    assert_eq!(
        find_task(&tasks, "python:.:test")
            .command
            .as_deref()
            .unwrap(),
        &["pytest"]
    );
    assert_eq!(
        find_task(&tasks, "python:.:security-audit")
            .command
            .as_deref()
            .unwrap(),
        &["bandit", "-r", "."]
    );
    assert_eq!(
        find_task(&tasks, "python:.:dependency-audit")
            .command
            .as_deref()
            .unwrap(),
        &["pip-audit"]
    );

    assert_eq!(
        find_task(&tasks, "python:.:security-audit").requirement,
        Requirement::Optional
    );
    assert_eq!(
        find_task(&tasks, "python:.:dependency-audit").requirement,
        Requirement::Optional
    );
    assert_eq!(
        find_task(&tasks, "python:.:format-check").requirement,
        Requirement::Required
    );

    // Deterministic IDs.
    assert_eq!(python::tasks(&project, &config), tasks);
}

#[test]
fn python_config_overrides_tool_names_and_arguments() {
    let root = fixture("python");
    let mut pkg = package("packages/api", Language::Python);
    pkg.source_roots = vec!["packages/api/src".to_string()];
    pkg.test_roots = vec!["packages/api/tests".to_string()];
    let project = project(root, &[Language::Python], vec![pkg]);
    let mut config = Config::default();
    config.tools.python = ToolSelection(
        [
            ("formatter".into(), "black".into()),
            ("linter".into(), "flake8".into()),
            ("typechecker".into(), "mypy".into()),
            ("tester".into(), "unittest".into()),
            ("security".into(), "semgrep".into()),
            ("dependency_audit".into(), "none".into()),
        ]
        .into_iter()
        .collect(),
    );

    let tasks = python::tasks(&project, &config);
    assert_eq!(
        find_task(&tasks, "python:packages/api:format-check")
            .command
            .as_deref()
            .unwrap(),
        &["black", "--check", "src"]
    );
    assert_eq!(
        find_task(&tasks, "python:packages/api:lint")
            .command
            .as_deref()
            .unwrap(),
        &["flake8", "src"]
    );
    assert_eq!(
        find_task(&tasks, "python:packages/api:typecheck")
            .command
            .as_deref()
            .unwrap(),
        &["mypy", "src"]
    );
    assert_eq!(
        find_task(&tasks, "python:packages/api:test")
            .command
            .as_deref()
            .unwrap(),
        &["python3", "-m", "unittest", "discover", "-s", "tests"]
    );
    assert_eq!(
        find_task(&tasks, "python:packages/api:security-audit")
            .command
            .as_deref()
            .unwrap(),
        &["semgrep", "scan", "--error", "--quiet", "src"]
    );
    assert_eq!(
        find_task(&tasks, "python:packages/api:security-audit").requirement,
        Requirement::Optional
    );

    let disabled = find_task(&tasks, "python:packages/api:dependency-audit");
    assert_eq!(disabled.requirement, Requirement::Unavailable);
    assert!(disabled.command.is_none());
    assert!(disabled
        .skipped_reason
        .as_deref()
        .unwrap()
        .contains("disabled"));
}

#[test]
fn python_unknown_configured_tool_is_explicitly_unavailable() {
    let root = fixture("python");
    let project = project(
        root,
        &[Language::Python],
        vec![package(".", Language::Python)],
    );
    let mut config = Config::default();
    config.tools.python = ToolSelection(
        [("formatter".into(), "totally-unknown-formatter".into())]
            .into_iter()
            .collect(),
    );

    let tools = python::tools(&project, &config);
    let tasks = python::tasks(&project, &config);
    let fmt = find_task(&tasks, "python:.:format-check");
    assert_eq!(fmt.command, None);
    assert_eq!(fmt.requirement, Requirement::Unavailable);
    assert!(fmt
        .skipped_reason
        .as_deref()
        .unwrap()
        .contains("totally-unknown-formatter"));
    assert_eq!(
        find_tool(&tools, "totally-unknown-formatter").requirement,
        Requirement::Unavailable
    );
}

#[test]
fn python_auto_tester_resolves_pytest_or_unittest() {
    let root = fixture("python");
    let project = project(
        root,
        &[Language::Python],
        vec![package(".", Language::Python)],
    );
    let mut config = Config::default();
    config.tools.python = ToolSelection([("tester".into(), "auto".into())].into_iter().collect());
    let tasks = python::tasks(&project, &config);
    let test = find_task(&tasks, "python:.:test");
    if which::which("pytest").is_ok() {
        assert_eq!(test.command.as_deref().unwrap(), &["pytest"]);
    } else {
        assert_eq!(test.command.as_deref().unwrap()[0], "python3");
        assert!(test.command.as_deref().unwrap().contains(&"-m".to_string()));
        assert!(test
            .command
            .as_deref()
            .unwrap()
            .contains(&"unittest".to_string()));
    }
}
