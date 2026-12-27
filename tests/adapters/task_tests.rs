use std::path::Path;

use repoctl::error::{ErrorClass, Severity};
use repoctl::execution::output::{format_run_report, format_task_results};
use repoctl::execution::task::{
    build_run_report, filter_tasks, order_tasks, required_tool_failures,
};
use repoctl::model::{Requirement, RunStatus, Task, TaskKind, TaskResult, TaskStatus, ToolStatus};

use crate::common::{argv_task, tool};

fn task_with_deps(id: &str, depends_on: &[&str]) -> Task {
    let mut task = argv_task(id, &["/bin/echo", id]);
    task.depends_on = depends_on.iter().map(|s| (*s).to_string()).collect();
    task
}

fn result(id: &str, status: TaskStatus, duration_ms: u64) -> TaskResult {
    TaskResult {
        task_id: id.to_string(),
        label: format!("label-{id}"),
        kind: TaskKind::Lint,
        status,
        exit_code: match status {
            TaskStatus::Passed => Some(0),
            TaskStatus::Failed => Some(1),
            _ => None,
        },
        stdout: format!("stdout-{id}\n"),
        stderr: format!("stderr-{id}\n"),
        duration_ms,
        tool_version: Some("1.0.0".to_string()),
        command: Some(vec!["/bin/echo".to_string(), id.to_string()]),
        diagnostics: if status == TaskStatus::Failed {
            vec![repoctl::error::Diagnostic::error("TOOL003", "failed badly")]
        } else {
            Vec::new()
        },
    }
}

#[test]
fn filter_tasks_preserves_order_and_matches_exact_kind() {
    let mut t1 = argv_task("a", &["/bin/echo", "a"]);
    t1.kind = TaskKind::FormatCheck;
    let mut t2 = argv_task("b", &["/bin/echo", "b"]);
    t2.kind = TaskKind::Lint;
    let mut t3 = argv_task("c", &["/bin/echo", "c"]);
    t3.kind = TaskKind::Custom("lint".to_string());
    let tasks = vec![t1, t2, t3];

    let filtered = filter_tasks(&tasks, &[TaskKind::Lint, TaskKind::FormatCheck]);
    assert_eq!(
        filtered.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    assert!(filter_tasks(&tasks, &[]).is_empty());
}

#[test]
fn order_tasks_is_topological_and_stable() {
    let tasks = vec![
        task_with_deps("a", &["b"]),
        task_with_deps("b", &[]),
        task_with_deps("c", &["b"]),
        task_with_deps("d", &[]),
    ];
    let ordered = order_tasks(tasks).expect("order_tasks");
    let ids: Vec<&str> = ordered.iter().map(|t| t.id.as_str()).collect();
    // b and d are independent and keep their relative order; a and c follow b.
    assert_eq!(ids[0], "b");
    assert_eq!(ids[1], "d");
    assert!(ids.iter().position(|id| *id == "a").unwrap() > 0);
    assert!(ids.iter().position(|id| *id == "c").unwrap() > 0);
}

#[test]
fn order_tasks_rejects_cycles_as_configuration_errors() {
    let tasks = vec![
        task_with_deps("a", &["b"]),
        task_with_deps("b", &["a"]),
        task_with_deps("c", &[]),
    ];
    let err = order_tasks(tasks).unwrap_err();
    assert!(matches!(
        err,
        repoctl::error::RepoctlError::Configuration(_)
    ));
    assert!(err.to_string().contains("cycle"));

    let self_cycle = vec![task_with_deps("a", &["a"])];
    assert!(order_tasks(self_cycle).is_err());
}

#[test]
fn order_tasks_ignores_dangling_dependencies() {
    let tasks = vec![
        task_with_deps("a", &["not-in-this-subset"]),
        task_with_deps("b", &["a", "a"]),
    ];
    let ordered = order_tasks(tasks).expect("order_tasks");
    assert_eq!(
        ordered.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["a", "b"]
    );
}

#[test]
fn build_run_report_computes_counts_status_and_timestamp() {
    let root = Path::new("/repo/üñîcode");
    let results = vec![
        result("a", TaskStatus::Passed, 10),
        result("b", TaskStatus::Skipped, 0),
    ];
    let report = build_run_report("check", root, results, Vec::new());
    assert_eq!(report.command, "check");
    assert_eq!(report.project_root, "/repo/üñîcode");
    assert_eq!(report.status, RunStatus::Partial);
    assert_eq!(report.summary.passed, 1);
    assert_eq!(report.summary.skipped, 1);
    assert_eq!(report.duration_ms, 10);
    assert!(chrono::DateTime::parse_from_rfc3339(&report.started_at).is_ok());

    let failed = build_run_report(
        "verify",
        root,
        vec![
            result("a", TaskStatus::Failed, 5),
            result("b", TaskStatus::Cancelled, 2),
        ],
        Vec::new(),
    );
    assert_eq!(failed.status, RunStatus::Failed);
    assert_eq!(failed.summary.failed, 1);
    assert_eq!(failed.summary.cancelled, 1);

    let cancelled = build_run_report(
        "test",
        root,
        vec![result("a", TaskStatus::Cancelled, 1)],
        Vec::new(),
    );
    assert_eq!(cancelled.status, RunStatus::Cancelled);

    let passed = build_run_report(
        "test",
        root,
        vec![result("a", TaskStatus::Passed, 3)],
        Vec::new(),
    );
    assert_eq!(passed.status, RunStatus::Passed);
}

#[test]
fn required_tool_failures_dedup_and_include_install_hint() {
    let statuses = vec![
        ToolStatus {
            name: "ruff".to_string(),
            command: "ruff".to_string(),
            version: None,
            available: false,
            required: true,
            purpose: "lint".to_string(),
            install_hint: Some("pip install ruff".to_string()),
        },
        ToolStatus {
            name: "pyright".to_string(),
            command: "pyright".to_string(),
            version: Some("1.1".to_string()),
            available: true,
            required: true,
            purpose: "typecheck".to_string(),
            install_hint: None,
        },
    ];
    let mut fmt = argv_task("py:.:fmt", &["ruff", "format", "--check"]);
    fmt.tool = Some(tool(
        "ruff",
        "ruff",
        Requirement::Required,
        "pip install ruff",
    ));
    let mut lint = argv_task("py:.:lint", &["ruff", "check"]);
    lint.tool = Some(tool(
        "ruff",
        "ruff",
        Requirement::Required,
        "pip install ruff",
    ));
    let mut type_task = argv_task("py:.:typecheck", &["pyright"]);
    type_task.tool = Some(tool(
        "pyright",
        "pyright",
        Requirement::Required,
        "npm i -g pyright",
    ));

    let diags = required_tool_failures(&statuses, &[fmt, lint, type_task]);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].id, "TOOL001");
    assert_eq!(diags[0].class, ErrorClass::MissingTool);
    assert_eq!(diags[0].severity, Severity::Critical);
    assert!(diags[0]
        .remediation
        .as_deref()
        .unwrap()
        .contains("pip install ruff"));
}

#[test]
fn output_formatting_shows_status_durations_diagnostics_and_verbose_details() {
    let results = vec![
        result("py:.:fmt", TaskStatus::Passed, 12),
        result("py:.:lint", TaskStatus::Failed, 34),
        result("py:.:typecheck", TaskStatus::Skipped, 0),
    ];
    let plain = format_task_results(&results, false);
    assert!(plain.contains("[PASS] py:.:fmt"));
    assert!(plain.contains("[FAIL] py:.:lint"));
    assert!(plain.contains("[SKIP] py:.:typecheck"));
    assert!(plain.contains("12ms"));
    assert!(plain.contains("TOOL003"));
    assert!(plain.contains("failed badly"));
    assert!(!plain.contains("stdout-py:.:fmt"));

    let verbose = format_task_results(&results, true);
    assert!(verbose.contains("$ /bin/echo py:.:fmt"));
    assert!(verbose.contains("stdout-py:.:fmt"));
    assert!(verbose.contains("stderr-py:.:lint"));
    assert!(verbose.contains("version: 1.0.0"));

    let report = build_run_report(
        "check",
        Path::new("."),
        results,
        vec![repoctl::error::Diagnostic::error(
            "TOOL001",
            "missing required tool",
        )],
    );
    let rendered = format_run_report(&report, false);
    assert!(rendered.contains("run 'check' (failed): 1 passed, 1 failed, 1 skipped, 0 cancelled"));
    assert!(rendered.contains("TOOL001"));
    assert!(rendered.contains("[FAIL] py:.:lint"));
}
