//! Shared helpers for all verification gates.

use crate::adapters;
use crate::commands::{select_tasks, synthetic_result, Context};
use crate::execution::{runner, task as task_util};
use crate::model::{
    findings_to_diagnostics, BaselineStatus, Finding, KaizenReport, RuleCategory, Task, TaskKind,
    TaskResult,
};

const TEST_KINDS: [TaskKind; 2] = [TaskKind::UnitTests, TaskKind::IntegrationTests];

/// Select test tasks. When `changed` is supplied and dependency mapping is
/// reliable, select only tasks for packages touching changed paths; otherwise
/// fall back to the full relevant suite and report the reason.
pub fn select_test_tasks(ctx: &Context, changed: Option<&[String]>) -> (Vec<Task>, bool, String) {
    let all = select_tasks(&adapters::tasks(&ctx.project, &ctx.config), &TEST_KINDS);
    let Some(changed) = changed else {
        return (
            all,
            true,
            "full suite requested or no Git change information".into(),
        );
    };
    if changed.is_empty() {
        return (
            all,
            true,
            "no pending changes detected; running full suite".into(),
        );
    }
    let global = changed.iter().any(|p| {
        p.starts_with(".repoctl/")
            || p == "docs/config.yaml"
            || p == "docs/policies.yaml"
            || p == "Cargo.toml"
            || p == "Cargo.lock"
            || p == "package.json"
            || p == "pnpm-lock.yaml"
            || p == "yarn.lock"
            || p == "package-lock.json"
            || p == "pyproject.toml"
            || p == "uv.lock"
            || p == "tsconfig.json"
    });
    if global || !ctx.config.workflow.incremental_tests {
        return (
            all,
            true,
            "global/config change or incremental disabled; full suite authoritative".into(),
        );
    }

    let mut selected = Vec::new();
    for task in &all {
        let cwd = task.cwd.as_deref().unwrap_or(".").trim_end_matches('/');
        let prefix = if cwd.is_empty() || cwd == "." {
            String::new()
        } else {
            format!("{cwd}/")
        };
        let relevant = changed.iter().any(|path| {
            let path = path.trim_start_matches("./");
            if !prefix.is_empty() && path != cwd && !path.starts_with(&prefix) {
                return false;
            }
            match task.language {
                Some(lang) => {
                    lang.extensions()
                        .iter()
                        .any(|ext| path.ends_with(&format!(".{ext}")))
                        || path.ends_with("/Cargo.toml")
                        || path.ends_with("/package.json")
                        || path.ends_with("/pyproject.toml")
                        || path.ends_with("/tsconfig.json")
                }
                None => true,
            }
        });
        if relevant {
            selected.push(task.clone());
        }
    }
    if selected.is_empty() {
        (
            all,
            true,
            "affected-test mapping uncertain for changed paths; fell back to full suite".into(),
        )
    } else {
        (
            selected,
            false,
            format!("affected packages for {} changed path(s)", changed.len()),
        )
    }
}

/// Apply optional `.repoctl/workflows/default.yaml` custom task ordering
/// (plan 05: "optional custom task order; built-in defaults otherwise").
/// Unknown names are ignored with a warning rather than silently dropping tasks.
pub fn order_by_workflow(ctx: &Context, command: &str, tasks: Vec<Task>) -> Vec<Task> {
    let Some(workflow) = ctx.workflow.as_ref() else {
        return tasks;
    };
    let Some(def) = workflow.workflows.get(command) else {
        return tasks;
    };
    let mut ordered = Vec::with_capacity(tasks.len());
    let mut remaining = tasks;
    for name in &def.tasks {
        let mut i = 0;
        while i < remaining.len() {
            let matches = remaining[i].kind.as_str() == *name
                || remaining[i].id == *name
                || remaining[i].id.ends_with(&format!(":{name}"));
            if matches {
                ordered.push(remaining.remove(i));
            } else {
                i += 1;
            }
        }
    }
    ordered.append(&mut remaining);
    ordered
}

/// Run tasks with workflow ordering and deterministic output.
pub fn run_task_list(
    ctx: &Context,
    command: &str,
    tasks: Vec<Task>,
) -> crate::error::Result<Vec<TaskResult>> {
    run_task_list_streaming(ctx, command, tasks, |_| {})
}

pub fn run_task_list_streaming(
    ctx: &Context,
    command: &str,
    tasks: Vec<Task>,
    on_result: impl FnMut(&TaskResult),
) -> crate::error::Result<Vec<TaskResult>> {
    if tasks.is_empty() {
        return Ok(Vec::new());
    }
    let ordered = order_by_workflow(ctx, command, tasks);
    let ordered = task_util::order_tasks(ordered)?;
    runner::run_tasks_with_progress(&ctx.root, &ordered, ctx.max_parallel(), on_result)
}

/// Retain only blocking (new or always-fail, not excepted, not baselined)
/// findings. Non-blocking findings are grandfathered or reported informally.
pub fn blocking(findings: &[Finding]) -> Vec<Finding> {
    findings
        .iter()
        .filter(|f| {
            f.exception.is_none()
                && matches!(
                    f.baseline_status,
                    BaselineStatus::New | BaselineStatus::AlwaysFail
                )
        })
        .cloned()
        .collect()
}

/// Convert Kaizen findings into blocking diagnostics.
pub fn findings_as_diagnostics(report: &KaizenReport) -> Vec<crate::error::Diagnostic> {
    let blocking: Vec<_> = report
        .findings
        .iter()
        .filter(|f| {
            f.exception.is_none()
                && !matches!(
                    f.baseline_status,
                    BaselineStatus::Baseline | BaselineStatus::Fixed
                )
        })
        .cloned()
        .collect();
    findings_to_diagnostics(&blocking, !report.passed)
}

/// Emit violations as non-blocking reported-only diagnostics when explicitly
/// allowed by `--allow-new-violations` (plan 03: still reports them).
pub fn reported_only_diagnostics(report: &KaizenReport) -> Vec<crate::error::Diagnostic> {
    let mut diags = findings_to_diagnostics(&report.findings, true);
    for d in &mut diags {
        d.skipped = true;
    }
    diags
}

/// One synthetic gate task for a policy category (architecture, documentation,
/// security). Records every blocking finding's fingerprint in `covered`.
pub fn category_task(
    kreport: &KaizenReport,
    id: &str,
    label: &str,
    kind: TaskKind,
    categories: &[RuleCategory],
    covered: &mut Vec<String>,
) -> Option<TaskResult> {
    let findings: Vec<Finding> = kreport
        .findings
        .iter()
        .filter(|f| categories.contains(&f.category))
        .cloned()
        .collect();
    if findings.is_empty() {
        return None;
    }
    let bad = blocking(&findings);
    let passed = bad.is_empty();
    let diags = findings_to_diagnostics(&bad, !passed);
    for f in &bad {
        covered.push(f.fingerprint.clone());
    }
    let detail = if bad.is_empty() {
        format!("{} baselined or excepted finding(s)", findings.len())
    } else {
        format!("{} blocking finding(s)", bad.len())
    };
    Some(synthetic_result(id, label, kind, passed, detail, diags))
}

/// Gate task for Kaizen findings outside the grouped categories.
pub fn remaining_kaizen_task(kreport: &KaizenReport, covered: &[String]) -> TaskResult {
    let remaining: Vec<Finding> = kreport
        .findings
        .iter()
        .filter(|f| !covered.contains(&f.fingerprint))
        .cloned()
        .collect();
    let bad = blocking(&remaining);
    if bad.is_empty() {
        synthetic_result(
            "kaizen-violations",
            "Kaizen violations",
            TaskKind::KaizenRatchet,
            true,
            format!("{} checked finding(s)", remaining.len()),
            Vec::new(),
        )
    } else {
        let diags = findings_to_diagnostics(&bad, true);
        synthetic_result(
            "kaizen-violations",
            "Kaizen violations",
            TaskKind::KaizenRatchet,
            false,
            format!("{} blocking finding(s)", bad.len()),
            diags,
        )
    }
}
